//! Checksums of a file (#259).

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
