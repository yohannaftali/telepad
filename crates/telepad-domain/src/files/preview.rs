//! Previews (#252): which files have one, up to which size, and what is shown.

use std::sync::Arc;

use super::markup::Block;
use super::syntax::Lang;
use super::text;

/// Text read for a preview; more on Load anyway, up to the editor's limit.
pub const TEXT_PART: u64 = 256 * 1024;
/// Pictures and archives larger than this are read only on Load anyway.
pub const BIG: u64 = 32 * 1024 * 1024;
/// Never read more than this, also on Load anyway.
pub const MOST: u64 = 256 * 1024 * 1024;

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
        blocks: Arc<Vec<Block>>,
        part: bool,
    },
    Image {
        /// As shown (scaled to fit `SHOW`), RGBA.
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
}
