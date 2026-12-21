//! SHA-256 and MD5 of one file for Properties (#259). This computer reads
//! the file; a host runs `sha256sum` / `md5sum` (the path as data, low
//! priority, time limit) and, when it has neither, the file is read over
//! SFTP and hashed here.

use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use md5::Md5;
use sha2::{Digest, Sha256};

use super::shell;
use crate::collector::SshSettings;
use crate::config::HostEntry;

/// A checksum read ends after this long.
pub const TIME_LIMIT: Duration = Duration::from_secs(600);

/// Lower-case hex digests.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sums {
    pub sha256: String,
    pub md5: String,
    /// How they were made: "this computer", "sha256sum on the host" or
    /// "read over SFTP".
    pub how: String,
}

impl Sums {
    /// Whether a pasted value is one of the two (spaces, case and a
    /// `sha256:` / `md5:` prefix do not matter). `None`: nothing pasted.
    pub fn check(&self, expected: &str) -> Option<bool> {
        let e: String = expected
            .trim()
            .trim_start_matches("sha256:")
            .trim_start_matches("SHA256:")
            .trim_start_matches("md5:")
            .trim_start_matches("MD5:")
            .split_whitespace()
            .next()?
            .to_ascii_lowercase();
        Some(e == self.sha256 || e == self.md5)
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Both digests of everything written to it.
#[derive(Default)]
pub struct Hasher {
    sha: Sha256,
    md5: Md5,
    pub bytes: u64,
}

impl Hasher {
    pub fn finish(self, how: &str) -> Sums {
        Sums {
            sha256: hex(&self.sha.finalize()),
            md5: hex(&self.md5.finalize()),
            how: how.to_string(),
        }
    }
}

impl std::io::Write for Hasher {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.sha.update(buf);
        self.md5.update(buf);
        self.bytes += buf.len() as u64;
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A file of this computer.
pub fn local(
    path: &str,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Result<Sums, String> {
    let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut h = Hasher::default();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        std::io::Write::write_all(&mut h, &buf[..n]).map_err(|e| e.to_string())?;
        progress(h.bytes);
    }
    Ok(h.finish("this computer"))
}

/// The script for a host: `sha256sum` and `md5sum`, the path as data.
pub fn script(path: &str, end: &str) -> Result<String, String> {
    let mut s = String::from("LC_ALL=C; export LC_ALL\nTL=600\n");
    s += &shell::heredoc("F", path, end)?;
    s += r#"[ -f "$F" ] || { echo "E|not a file: $F"; exit 3; }
command -v sha256sum >/dev/null 2>&1 && command -v md5sum >/dev/null 2>&1 || { echo "X|none"; exit 0; }
"#;
    s += shell::SLOW;
    s += r#"a=$($T $P sha256sum < "$F") || { echo "E|cannot read $F"; exit 4; }
b=$($T $P md5sum < "$F") || { echo "E|cannot read $F"; exit 4; }
echo "S|${a%% *}"
echo "M|${b%% *}"
exit 0
"#;
    Ok(s)
}

/// A file of a host. `Ok(None)`: no `sha256sum` / `md5sum` there; read it
/// over SFTP into a [`Hasher`].
pub fn remote(
    settings: &SshSettings,
    host: &HostEntry,
    path: &str,
    cancel: &AtomicBool,
) -> Result<Option<Sums>, String> {
    let script = script(path, &shell::marker("SUM"))?;
    let (mut sha, mut md5, mut fail, mut none) = (None, None, None, false);
    let ran = shell::run(
        settings,
        host,
        &script,
        cancel,
        TIME_LIMIT,
        &mut |line| {
            if let Some(v) = line.strip_prefix("S|") {
                sha = Some(v.trim().to_ascii_lowercase());
            } else if let Some(v) = line.strip_prefix("M|") {
                md5 = Some(v.trim().to_ascii_lowercase());
            } else if let Some(e) = line.strip_prefix("E|") {
                fail = Some(e.to_string());
            } else if line == "X|none" {
                none = true;
            }
            true
        },
        &mut || {},
    )?;
    if ran.cancelled {
        return Err("Cancelled".into());
    }
    if ran.timed_out {
        return Err("Stopped after 10 minutes".into());
    }
    if let Some(e) = fail {
        return Err(e);
    }
    if none {
        return Ok(None);
    }
    match (sha, md5) {
        (Some(sha256), Some(md5)) if sha256.len() == 64 && md5.len() == 32 => Ok(Some(Sums {
            sha256,
            md5,
            how: "sha256sum / md5sum on the host".into(),
        })),
        _ => Err(ran.explain()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digests_of_known_text_and_the_expected_box() {
        let p = std::env::temp_dir().join(format!("telepad-sum-{}", std::process::id()));
        std::fs::write(&p, b"abc").unwrap();
        let no = AtomicBool::new(false);
        let s = local(&p.display().to_string(), &no, &mut |_| {}).unwrap();
        std::fs::remove_file(&p).unwrap();
        assert_eq!(
            s.sha256,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(s.md5, "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(s.check(""), None);
        assert_eq!(
            s.check(" 900150983CD24FB0D6963F7D28E17F72  file.bin"),
            Some(true)
        );
        assert_eq!(s.check(&format!("sha256:{}", s.sha256)), Some(true));
        assert_eq!(s.check("deadbeef"), Some(false));
        let yes = AtomicBool::new(true);
        let p2 = std::env::temp_dir().join(format!("telepad-sum2-{}", std::process::id()));
        std::fs::write(&p2, b"x").unwrap();
        assert!(local(&p2.display().to_string(), &yes, &mut |_| {}).is_err());
        std::fs::remove_file(&p2).unwrap();
    }

    #[test]
    fn the_host_script_takes_the_path_as_data() {
        let s = script("/srv/$(rm -rf ~)/a b", "TPS").unwrap();
        assert!(s.contains("\n/srv/$(rm -rf ~)/a b\nTPS\n"));
        assert!(s.contains("sha256sum < \"$F\"") && !s.contains("sudo"));
        assert!(script("a\nb", "TPS").is_err());
    }
}
