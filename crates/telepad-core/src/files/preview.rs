//! Previews of files (#252): what kind a file is, how much of it is read, and
//! what is shown: text with its charset, Markdown, a picture scaled to fit,
//! or the list of an archive. Nothing outside the bytes read is ever loaded.

use std::io::Read;

use super::syntax::Lang;
use super::{Entry, text};

/// Text read for a preview; more on Load anyway, up to the editor's limit.
pub const TEXT_PART: u64 = 256 * 1024;
/// Pictures and archives larger than this are read only on Load anyway.
pub const BIG: u64 = 32 * 1024 * 1024;
/// Never read more than this, also on Load anyway.
pub const MOST: u64 = 256 * 1024 * 1024;
/// Pictures with more pixels are refused before they are decoded.
pub const MAX_PIXELS: u64 = 80_000_000;
/// The longest side of a picture as shown.
pub const SHOW: u32 = 2048;
/// Entries of an archive listed.
pub const ENTRIES: usize = 5000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Markdown,
    Image,
    Svg,
    Zip,
    Tar,
    TarGz,
    /// No preview, and why.
    Other(&'static str),
}

fn ext(name: &str) -> String {
    let n = name.to_lowercase();
    if n.ends_with(".tar.gz") {
        return "tar.gz".into();
    }
    n.rsplit_once('.')
        .map(|(_, e)| e.to_string())
        .unwrap_or_default()
}

/// The kind of a file, by its name.
pub fn kind_of(name: &str) -> Kind {
    match ext(name).as_str() {
        "md" | "markdown" => Kind::Markdown,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" => Kind::Image,
        "svg" => Kind::Svg,
        "zip" | "jar" => Kind::Zip,
        "tar" => Kind::Tar,
        "tar.gz" | "tgz" => Kind::TarGz,
        "pdf" => Kind::Other("PDF is not previewed yet"),
        "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "odp" => {
            Kind::Other("Office documents are not previewed yet")
        }
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "mp3" | "flac" | "wav" | "ogg" | "m4a" => {
            Kind::Other("Video and audio are not previewed")
        }
        "cr2" | "cr3" | "nef" | "arw" | "dng" | "raf" | "orf" | "rw2" | "heic" | "avif" => {
            Kind::Other("This picture format is not previewed yet")
        }
        "7z" | "rar" | "xz" | "bz2" | "zst" | "gz" => {
            Kind::Other("Only zip, tar and tar.gz archives are listed")
        }
        "exe" | "dll" | "so" | "dylib" | "msi" | "bin" | "iso" | "img" | "qcow2" | "vmdk" => {
            Kind::Other("A program or disk image")
        }
        _ => Kind::Text,
    }
}

/// How much of a file of `size` bytes to read. `full`: Load anyway.
pub fn limit(kind: Kind, size: u64, full: bool) -> u64 {
    match kind {
        Kind::Text | Kind::Markdown if full => text::MAX_EDIT,
        Kind::Text | Kind::Markdown => TEXT_PART,
        Kind::Other(_) => 0,
        _ if full => MOST,
        _ => size.min(BIG),
    }
}

/// Why a file is not read without Load anyway, if it is not.
pub fn too_big(kind: Kind, size: u64) -> Option<String> {
    let big = matches!(
        kind,
        Kind::Image | Kind::Svg | Kind::Zip | Kind::Tar | Kind::TarGz
    );
    (big && size > BIG).then(|| {
        let mb = |n: u64| format!("{} MiB", n / (1024 * 1024));
        format!("{} is larger than {} for a preview", mb(size), mb(BIG))
    })
}

/// A preview, ready to show.
#[derive(Debug, Clone, PartialEq)]
pub enum Shown {
    Text {
        text: String,
        lang: Lang,
        charset: String,
        /// Only the start was read.
        part: bool,
    },
    Markdown {
        text: String,
        part: bool,
    },
    Image {
        /// As shown (scaled to fit [`SHOW`]), RGBA.
        width: u32,
        height: u32,
        rgba: Vec<u8>,
        /// The picture's own size and format.
        src_width: u32,
        src_height: u32,
        format: &'static str,
    },
    Archive {
        /// (path, size, folder)
        entries: Vec<(String, u64, bool)>,
        more: bool,
    },
    Folder {
        files: usize,
        folders: usize,
        /// Of the files directly in it.
        bytes: u64,
    },
}

/// Build the preview of `name` from its first bytes; `part`: the file is
/// longer than `bytes`.
pub fn build(name: &str, bytes: &[u8], part: bool) -> Result<Shown, String> {
    // A part of a text ends at a whole line, never inside a character.
    let bytes = match bytes.iter().rposition(|&c| c == b'\n') {
        Some(i) if part && bytes.len() - i < 64 * 1024 => &bytes[..=i],
        _ => bytes,
    };
    match kind_of(name) {
        Kind::Text => {
            let d = text::decode(bytes).map_err(|e| {
                if part && e.contains("encoding") {
                    format!("{e} (only the start was read)")
                } else {
                    e
                }
            })?;
            let first = d.text.lines().next().unwrap_or("");
            Ok(Shown::Text {
                lang: Lang::detect(name, first),
                charset: d.charset.name().to_string(),
                text: d.text,
                part,
            })
        }
        Kind::Markdown => Ok(Shown::Markdown {
            text: text::decode(bytes)?.text,
            part,
        }),
        Kind::Image => image(bytes, SHOW),
        Kind::Svg => svg(bytes, SHOW),
        Kind::Zip => zip_list(bytes),
        Kind::Tar => tar_list(bytes),
        Kind::TarGz => {
            let mut raw = Vec::new();
            flate2::read::MultiGzDecoder::new(bytes)
                .take(MOST)
                .read_to_end(&mut raw)
                .map_err(|e| format!("not a gzip file: {e}"))?;
            tar_list(&raw)
        }
        Kind::Other(why) => Err(why.to_string()),
    }
}

/// A folder from its entries.
pub fn folder(entries: &[Entry]) -> Shown {
    let folders = entries.iter().filter(|e| e.is_dir()).count();
    let bytes = entries.iter().filter(|e| !e.is_dir()).map(|e| e.size).sum();
    Shown::Folder {
        files: entries.len() - folders,
        folders,
        bytes,
    }
}

/// A picture of a file by its name, its longest side at most `most` pixels.
pub(crate) fn picture(name: &str, bytes: &[u8], most: u32) -> Result<Shown, String> {
    match kind_of(name) {
        Kind::Image => image(bytes, most),
        Kind::Svg => svg(bytes, most),
        _ => Err("not a picture Telepad can show".into()),
    }
}

fn fit(w: u32, h: u32, most: u32) -> (u32, u32) {
    let longest = w.max(h).max(1);
    if longest <= most {
        return (w.max(1), h.max(1));
    }
    let f = f64::from(most) / f64::from(longest);
    (
        ((f64::from(w) * f).round() as u32).max(1),
        ((f64::from(h) * f).round() as u32).max(1),
    )
}

fn image(bytes: &[u8], most: u32) -> Result<Shown, String> {
    use image::{ImageReader, imageops::FilterType};
    let reader = ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let format = match reader.format() {
        Some(image::ImageFormat::Png) => "PNG",
        Some(image::ImageFormat::Jpeg) => "JPEG",
        Some(image::ImageFormat::Gif) => "GIF",
        Some(image::ImageFormat::WebP) => "WebP",
        Some(image::ImageFormat::Bmp) => "BMP",
        _ => return Err("not a picture Telepad can show".into()),
    };
    let (w, h) = reader
        .into_dimensions()
        .map_err(|e| format!("a broken {format} file: {e}"))?;
    if u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err(format!("{w} × {h} pixels is too large for a preview"));
    }
    let mut reader = ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(w);
    limits.max_image_height = Some(h);
    limits.max_alloc = Some(MAX_PIXELS * 4 + 1024 * 1024);
    reader.limits(limits);
    let img = reader
        .decode()
        .map_err(|e| format!("a broken {format} file: {e}"))?;
    let (sw, sh) = fit(w, h, most);
    let img = if (sw, sh) == (w, h) {
        img.into_rgba8()
    } else {
        img.resize_exact(sw, sh, FilterType::Triangle).into_rgba8()
    };
    Ok(Shown::Image {
        width: sw,
        height: sh,
        rgba: img.into_raw(),
        src_width: w,
        src_height: h,
        format,
    })
}

fn svg(bytes: &[u8], most: u32) -> Result<Shown, String> {
    use resvg::{tiny_skia, usvg};
    let opt = usvg::Options {
        // Nothing from outside: no files, no links; pictures inside the
        // file itself (data URLs) only. No fonts are loaded either.
        resources_dir: None,
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: usvg::ImageHrefResolver::default_data_resolver(),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    };
    let tree = usvg::Tree::from_data(bytes, &opt).map_err(|e| format!("a broken SVG file: {e}"))?;
    let size = tree.size();
    let (w, h) = (size.width().ceil() as u32, size.height().ceil() as u32);
    if u64::from(w) * u64::from(h) > MAX_PIXELS || w == 0 || h == 0 {
        return Err(format!("{w} × {h} is not a size Telepad shows"));
    }
    let (sw, sh) = fit(w, h, most);
    let mut pix = tiny_skia::Pixmap::new(sw, sh).ok_or("no room for the picture")?;
    let t = tiny_skia::Transform::from_scale(sw as f32 / w as f32, sh as f32 / h as f32);
    resvg::render(&tree, t, &mut pix.as_mut());
    // tiny-skia keeps premultiplied colours.
    let rgba = pix
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect();
    Ok(Shown::Image {
        width: sw,
        height: sh,
        rgba,
        src_width: w,
        src_height: h,
        format: "SVG",
    })
}

fn zip_list(bytes: &[u8]) -> Result<Shown, String> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .map_err(|e| format!("not a zip file (or only its start was read): {e}"))?;
    let n = z.len();
    let mut entries = Vec::new();
    for i in 0..n.min(ENTRIES) {
        if let Ok(f) = z.by_index_raw(i) {
            let name = f.name().map(|n| n.into_owned()).unwrap_or_default();
            entries.push((name, f.size(), f.is_dir()));
        }
    }
    Ok(Shown::Archive {
        entries,
        more: n > ENTRIES,
    })
}

/// The entries of a tar archive (ustar and GNU long names).
pub fn tar_list(bytes: &[u8]) -> Result<Shown, String> {
    let field = |b: &[u8]| {
        let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
        String::from_utf8_lossy(&b[..end]).into_owned()
    };
    let octal = |b: &[u8]| {
        let s = field(b);
        u64::from_str_radix(s.trim(), 8).ok()
    };
    let mut entries = Vec::new();
    let mut at = 0usize;
    let mut long: Option<String> = None;
    while at + 512 <= bytes.len() {
        let h = &bytes[at..at + 512];
        if h.iter().all(|&c| c == 0) {
            break;
        }
        // The checksum counts its own field as spaces.
        let sum: u64 = h
            .iter()
            .enumerate()
            .map(|(i, &c)| {
                if (148..156).contains(&i) {
                    32
                } else {
                    u64::from(c)
                }
            })
            .sum();
        if octal(&h[148..156]) != Some(sum) {
            if entries.is_empty() {
                return Err("not a tar archive".into());
            }
            break;
        }
        let size = octal(&h[124..136]).unwrap_or(0);
        let kind = h[156];
        let data = at + 512;
        let next = data + size.div_ceil(512) as usize * 512;
        if kind == b'L' {
            let end = (data + size as usize).min(bytes.len());
            long = Some(field(&bytes[data.min(end)..end]));
        } else {
            let mut name = field(&h[0..100]);
            if &h[257..262] == b"ustar" {
                let prefix = field(&h[345..500]);
                if !prefix.is_empty() {
                    name = format!("{prefix}/{name}");
                }
            }
            let name = long.take().unwrap_or(name);
            if !matches!(kind, b'x' | b'g') {
                entries.push((name, size, kind == b'5'));
            }
        }
        if entries.len() >= ENTRIES {
            return Ok(Shown::Archive {
                entries,
                more: true,
            });
        }
        at = next;
    }
    if entries.is_empty() && bytes.iter().any(|&c| c != 0) {
        return Err("not a tar archive".into());
    }
    Ok(Shown::Archive {
        entries,
        more: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_and_limits() {
        assert_eq!(kind_of("README.MD"), Kind::Markdown);
        assert_eq!(kind_of("a.tar.gz"), Kind::TarGz);
        assert_eq!(kind_of("photo.JPEG"), Kind::Image);
        assert_eq!(kind_of("nginx.conf"), Kind::Text);
        assert_eq!(kind_of("Makefile"), Kind::Text);
        assert!(matches!(kind_of("a.pdf"), Kind::Other(_)));
        assert_eq!(limit(Kind::Text, 10, false), TEXT_PART);
        assert_eq!(limit(Kind::Image, 10, false), 10);
        assert_eq!(limit(Kind::Image, BIG + 1, false), BIG);
        assert!(too_big(Kind::Image, BIG + 1).is_some());
        assert!(too_big(Kind::Text, BIG + 1).is_none(), "text: its start");
    }

    fn png(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba([10, 20, 30, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn pictures_are_checked_scaled_and_refused_by_size() {
        let Shown::Image {
            width,
            height,
            rgba,
            src_width,
            format,
            ..
        } = build("a.png", &png(3000, 1000), false).unwrap()
        else {
            panic!()
        };
        assert_eq!((width, height, src_width, format), (2048, 683, 3000, "PNG"));
        assert_eq!(rgba.len(), 2048 * 683 * 4);
        assert_eq!(&rgba[..4], &[10, 20, 30, 255]);
        // Header of a 20000 × 20000 PNG: refused before decoding.
        let mut big = png(1, 1);
        big[16..20].copy_from_slice(&20000u32.to_be_bytes());
        big[20..24].copy_from_slice(&20000u32.to_be_bytes());
        let mut crc = flate2::Crc::new();
        crc.update(&big[12..29]);
        big[29..33].copy_from_slice(&crc.sum().to_be_bytes());
        let e = build("big.png", &big, false).unwrap_err();
        assert!(e.contains("too large"), "{e}");
        assert!(build("x.png", b"\x89PNG\r\n\x1a\nbroken", false).is_err());
        assert!(build("x.jpg", b"not a picture", false).is_err());
    }

    #[test]
    fn svg_loads_nothing_from_outside() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="40" height="20">
            <rect width="40" height="20" fill="#ff0000"/>
            <image href="/etc/passwd" width="10" height="10"/>
            <image xlink:href="https://example.invalid/x.png" width="10" height="10"/>
        </svg>"##;
        let Shown::Image {
            width,
            height,
            rgba,
            ..
        } = build("a.svg", svg, false).unwrap()
        else {
            panic!()
        };
        assert_eq!((width, height), (40, 20));
        assert_eq!(&rgba[..4], &[255, 0, 0, 255]);
        assert!(build("a.svg", b"<svg", false).is_err());
    }

    #[test]
    fn text_keeps_its_charset_and_says_when_it_is_a_part() {
        let Shown::Text {
            text,
            lang,
            charset,
            part,
        } = build("deploy.sh", "#!/bin/sh\necho ü\n".as_bytes(), true).unwrap()
        else {
            panic!()
        };
        assert!(text.contains('ü') && part);
        assert_eq!((lang, charset.as_str()), (Lang::Shell, "UTF-8"));
        assert!(build("x.txt", b"\x00\x01\x02bin", false).is_err());
        let md = build("a.md", b"# Title", false).unwrap();
        assert!(matches!(md, Shown::Markdown { text, part: false } if text == "# Title"));
    }

    #[test]
    fn archives_are_listed() {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let o = zip::write::SimpleFileOptions::default();
        z.add_directory("site/", o).unwrap();
        z.start_file("site/index.html", o).unwrap();
        std::io::Write::write_all(&mut z, b"hello").unwrap();
        let bytes = z.finish().unwrap().into_inner();
        let Shown::Archive { entries, more } = build("a.zip", &bytes, false).unwrap() else {
            panic!()
        };
        assert!(!more);
        assert_eq!(entries[1], ("site/index.html".into(), 5, false));
        assert!(entries[0].2);
        assert!(build("a.zip", &bytes[..20], true).is_err());

        // A tar with a long name, and gzipped.
        let mut tar = Vec::new();
        let mut put = |name: &str, kind: u8, data: &[u8]| {
            let mut h = [0u8; 512];
            h[..name.len().min(100)].copy_from_slice(&name.as_bytes()[..name.len().min(100)]);
            h[124..136].copy_from_slice(format!("{:011o}\0", data.len()).as_bytes());
            h[156] = kind;
            h[257..263].copy_from_slice(b"ustar\0");
            h[148..156].copy_from_slice(b"        ");
            let sum: u32 = h.iter().map(|&c| u32::from(c)).sum();
            h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
            tar.extend_from_slice(&h);
            tar.extend_from_slice(data);
            tar.resize(tar.len().div_ceil(512) * 512, 0);
        };
        let long = format!("{}/file.txt", "d".repeat(120));
        put("././@LongLink", b'L', long.as_bytes());
        put("short", b'0', b"abc");
        put("dir/", b'5', b"");
        tar.extend_from_slice(&[0u8; 1024]);
        let Shown::Archive { entries, .. } = build("a.tar", &tar, false).unwrap() else {
            panic!()
        };
        assert_eq!(
            entries,
            [(long.clone(), 3, false), ("dir/".into(), 0, true)]
        );
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        std::io::Write::write_all(&mut gz, &tar).unwrap();
        let Shown::Archive { entries, .. } = build("a.tgz", &gz.finish().unwrap(), false).unwrap()
        else {
            panic!()
        };
        assert_eq!(entries.len(), 2);
        assert!(build("a.tar", b"nonsense", false).is_err());
    }
}
