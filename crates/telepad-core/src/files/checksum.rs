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

/// The script for [`remote_many`]: one `sha256sum` per path, the paths as
/// data lines of a quoted here-document.
pub fn many_script(paths: &[String], end: &str) -> Result<String, String> {
    let mut s = String::from("LC_ALL=C; export LC_ALL\nTL=600\n");
    s += "command -v sha256sum >/dev/null 2>&1 || { echo \"X|none\"; exit 0; }\n";
    s += shell::SLOW;
    s += "while IFS= read -r f; do\n  h=$($P sha256sum < \"$f\" 2>/dev/null) && echo \"S|${h%% *}\" || echo \"S|\"\ndone <<'";
    s += end;
    s += "'\n";
    for p in paths {
        if p.contains(['\n', '\r', '\0']) || p == end {
            return Err(format!("{p}: cannot be checked (line break in the name)"));
        }
        s += p;
        s += "\n";
    }
    s += end;
    s += "\nexit 0\n";
    Ok(s)
}

/// SHA-256 of many files of a host in one read-only script (#256 Verify).
/// `Ok(None)`: no `sha256sum` there (read them back instead). One entry per
/// path, `None` where the file could not be read.
pub fn remote_many(
    settings: &SshSettings,
    host: &HostEntry,
    paths: &[String],
    cancel: &AtomicBool,
) -> Result<Option<Vec<Option<String>>>, String> {
    let script = many_script(paths, &shell::marker("VERIFY"))?;
    let mut out = Vec::new();
    let mut none = false;
    let ran = shell::run(
        settings,
        host,
        &script,
        cancel,
        TIME_LIMIT,
        &mut |line| {
            if line == "X|none" {
                none = true;
            } else if let Some(v) = line.strip_prefix("S|") {
                let v = v.trim().to_ascii_lowercase();
                out.push((v.len() == 64).then_some(v));
            }
            true
        },
        &mut || {},
    )?;
    if ran.cancelled {
        return Err("Cancelled".into());
    }
    if none {
        return Ok(None);
    }
    if out.len() != paths.len() {
        return Err(ran.explain());
    }
    Ok(Some(out))
}

/// What is said about a copy that is not like its source.
pub const DIFFERS: &str = "verify failed, the copy differs (SHA-256)";

/// Verify a file copied as text (#256): its copy must be the source with the
/// target's line ends. Both are read (at most `transfer::MAX_TEXT`).
pub fn verify_text(
    dir: super::transfer::Direction,
    src: &str,
    dst: &str,
    other: &mut dyn super::transfer::Remote,
    cancel: &AtomicBool,
) -> Result<bool, String> {
    use super::transfer::{Direction, convert_eol};
    let (here, there) = match dir {
        Direction::Upload => (src, dst),
        Direction::Download => (dst, src),
    };
    let here = std::fs::read(here).map_err(|e| e.to_string())?;
    let mut far = Vec::new();
    other.get(there, &mut far, cancel, &mut |_| {})?;
    let (from, to, crlf) = match dir {
        Direction::Upload => (here, far, other.crlf()),
        Direction::Download => (far, here, cfg!(windows)),
    };
    let want = convert_eol(&from, crlf).unwrap_or(from);
    Ok(Sha256::digest(&want) == Sha256::digest(&to))
}

/// A copied file to verify: what the user sees, this computer's path, the
/// other side's path.
pub type Pair = (String, String, String);

/// Compare SHA-256 of both sides of copied files (#256). `remote`: digests
/// of the other side's paths from [`remote_many`]; `None`: read them back
/// through `other`. Returns (position in `pairs`, what is wrong) per file
/// that differs or could not be read; stops quietly on `cancel`.
pub fn verify(
    pairs: &[Pair],
    remote: Option<Vec<Option<String>>>,
    other: &mut dyn super::transfer::Remote,
    cancel: &AtomicBool,
) -> Vec<(usize, String)> {
    let mut bad = Vec::new();
    for (k, (label, here, there)) in pairs.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let a = match local(here, cancel, &mut |_| {}) {
            Ok(s) => s.sha256,
            Err(e) => {
                bad.push((k, format!("{label}: not verified, {e}")));
                continue;
            }
        };
        let b = match &remote {
            Some(v) => v.get(k).cloned().flatten(),
            None => {
                let mut h = Hasher::default();
                other
                    .get(there, &mut h, cancel, &mut |_| {})
                    .ok()
                    .map(|()| h.finish("").sha256)
            }
        };
        match b {
            Some(b) if b == a => {}
            Some(_) => bad.push((k, format!("{label}: {DIFFERS}"))),
            None => {
                let why = "not verified, the other side could not be read";
                bad.push((k, format!("{label}: {why}")));
            }
        }
    }
    bad
}

#[cfg(test)]
mod many_tests {
    use super::*;

    #[test]
    fn paths_are_data_lines() {
        let s = many_script(&["/a/$(id) b".into(), "/c".into()], "TPV").unwrap();
        assert!(s.contains("<<'TPV'\n/a/$(id) b\n/c\nTPV\n"));
        assert!(many_script(&["a\nb".into()], "TPV").is_err());
        assert!(many_script(&["TPV".into()], "TPV").is_err());
    }

    #[test]
    fn verify_names_files_that_differ() {
        let d = std::env::temp_dir().join(format!("telepad-verify-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let p = |n: &str| d.join(n).display().to_string();
        std::fs::write(d.join("a"), b"same").unwrap();
        std::fs::write(d.join("a2"), b"same").unwrap();
        std::fs::write(d.join("b"), b"one").unwrap();
        std::fs::write(d.join("b2"), b"two").unwrap();
        let pairs = vec![
            ("a".to_string(), p("a"), p("a2")),
            ("b".to_string(), p("b"), p("b2")),
            ("c".to_string(), p("a"), p("gone")),
        ];
        let no = AtomicBool::new(false);
        let mut this = super::super::transfer::ThisComputer;
        let bad = verify(&pairs, None, &mut this, &no);
        assert_eq!(bad.iter().map(|b| b.0).collect::<Vec<_>>(), [1, 2]);
        assert!(bad[0].1.contains("b: verify failed") && bad[1].1.contains("could not be read"));
        let crlf = &b"x\r\ny\r\n"[..];
        std::fs::write(d.join("t"), crlf).unwrap();
        std::fs::write(d.join("t2"), if cfg!(windows) { crlf } else { b"x\ny\n" }).unwrap();
        let up = super::super::transfer::Direction::Upload;
        assert_eq!(verify_text(up, &p("t"), &p("t2"), &mut this, &no), Ok(true));
        assert_eq!(verify_text(up, &p("t"), &p("b"), &mut this, &no), Ok(false));
        let same = local(&p("a"), &no, &mut |_| {}).unwrap().sha256;
        let given = Some(vec![Some(same.clone()), Some(same), None]);
        assert_eq!(verify(&pairs, given, &mut this, &no).len(), 2);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
