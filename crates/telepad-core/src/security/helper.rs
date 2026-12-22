//! The read-only security helper (#236): `secread.sh` installed as a
//! root-owned program that takes no arguments, allowed by one sudoers line.
//!
//! Owner decision on #236: installed and removed only from a terminal the
//! user opened, after the exact commands and the helper's SHA-256 were shown
//! and Enter was pressed; sudo asks for the password. Never from a refresh or
//! in the background. A broad rule (`NOPASSWD: /bin/cat`, `find`, an editor)
//! would hand out root, so Telepad never asks for one.

pub use telepad_domain::security::helper::*;

/// gzip (RFC 1952) of `data`: the setup script travels as
/// `base64 | gzip -dc` so it fits a terminal command line (Windows limits
/// it to 32 767 characters, 8 191 through cmd.exe).
pub fn gzip(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];
    out.extend(miniz_oxide::deflate::compress_to_vec(data, 9));
    out.extend(crc32(data).to_le_bytes());
    out.extend((data.len() as u32).to_le_bytes());
    out
}

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xffff_ffffu32;
    for &b in data {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 == 1 {
                (c >> 1) ^ 0xedb8_8320
            } else {
                c >> 1
            };
        }
    }
    !c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gzip_matches_known_output_and_shrinks_the_setup() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        let g = gzip(setup_script().as_bytes());
        assert_eq!(&g[..3], &[0x1f, 0x8b, 8]);
        let back = miniz_oxide::inflate::decompress_to_vec(&g[10..g.len() - 8]).unwrap();
        assert_eq!(back, setup_script().as_bytes());
        // base64 of it stays well under Windows' 32 767-character command line.
        assert!(g.len() * 4 / 3 < 16_000, "{}", g.len());
    }
}
