//! How a folder is shown in the file window (#260): details or icons, sort,
//! groups and columns, remembered per folder; kinds of files for their
//! icons and groups; thumbnails of pictures.

pub use telepad_domain::files::view::*;

use super::preview;

/// Decode a picture small; checked as a preview is (pixels first, nothing
/// loaded from outside).
pub fn thumb(name: &str, bytes: &[u8]) -> Result<Thumb, String> {
    match preview::picture(name, bytes, THUMB)? {
        preview::Shown::Image {
            width,
            height,
            rgba,
            ..
        } => Ok(Thumb {
            width,
            height,
            rgba,
        }),
        _ => Err("not a picture".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::{Entry, Kind};

    fn look(sort: Column) -> Look {
        Look {
            sort,
            ..Default::default()
        }
    }

    #[test]
    fn remembered_folders_are_limited_and_saved() {
        let mut v = Views::default();
        for i in 0..FOLDERS_MAX + 5 {
            v.set(&format!("/d{i}"), &look(Column::Size));
        }
        assert_eq!(v.folders.len(), FOLDERS_MAX);
        assert_eq!(v.look("/d0"), Look::default(), "the oldest went");
        let t = serde_json::to_string(&v).unwrap();
        assert_eq!(serde_json::from_str::<Views>(&t).unwrap(), v);
        if cfg!(windows) {
            v.set("C:\\Users\\Me", &look(Column::Owner));
            assert_eq!(v.look("c:\\users\\me\\docs").sort, Column::Owner);
        }
    }

    #[test]
    fn thumbnails_are_small_and_checked() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="100"><rect width="400" height="100" fill="#ff0000"/></svg>"##;
        let t = thumb("a.svg", svg).unwrap();
        assert_eq!((t.width, t.height), (160, 40));
        assert_eq!(&t.rgba[..4], &[255, 0, 0, 255]);
        assert!(thumb("a.png", b"not one").is_err());
        assert!(thumb("a.txt", b"text").is_err());
        let e = |name: &str| Entry {
            name: name.into(),
            kind: Kind::File,
            size: 9,
            ..Default::default()
        };
        assert!(has_thumb(&e("a.PNG")) && !has_thumb(&e("a.tiff")));
    }
}
