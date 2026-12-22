//! My keys (#101): kinds of key files, what one holds, and names and places of
//! new ones. Reading, converting and generating is `telepad_core::local_keys`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// What a key file holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    /// `-----BEGIN OPENSSH PRIVATE KEY-----` (ssh-keygen's default).
    OpenSsh,
    /// PuTTY `.ppk`, version 2 or 3.
    Ppk2,
    Ppk3,
    /// `-----BEGIN RSA PRIVATE KEY-----`.
    Pkcs1Pem,
    /// `-----BEGIN EC PRIVATE KEY-----`.
    Sec1Pem,
    /// `-----BEGIN PRIVATE KEY-----`.
    Pkcs8Pem,
    /// `-----BEGIN ENCRYPTED PRIVATE KEY-----`.
    Pkcs8EncryptedPem,
    /// Binary PKCS#8.
    Der,
    /// `.p12` / `.pfx`.
    Pkcs12,
    /// JSON Web Key with `"d"`.
    Jwk,
    /// `-----BEGIN PGP PRIVATE KEY BLOCK-----` (recognised, not converted).
    OpenPgp,
    /// Old PEM encrypted with `Proc-Type: 4,ENCRYPTED` (not converted).
    LegacyEncryptedPem,
}

impl Format {
    pub fn label(self) -> &'static str {
        match self {
            Format::OpenSsh => "OpenSSH",
            Format::Ppk2 => "PuTTY PPK v2",
            Format::Ppk3 => "PuTTY PPK v3",
            Format::Pkcs1Pem => "PEM (PKCS#1)",
            Format::Sec1Pem => "PEM (SEC1)",
            Format::Pkcs8Pem => "PKCS#8 PEM",
            Format::Pkcs8EncryptedPem => "PKCS#8 PEM, encrypted",
            Format::Der => "DER (PKCS#8)",
            Format::Pkcs12 => "PKCS#12",
            Format::Jwk => "JWK",
            Format::OpenPgp => "OpenPGP",
            Format::LegacyEncryptedPem => "PEM, legacy encryption",
        }
    }
}

/// Formats a key can be written as (Convert / Export).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Target {
    OpenSsh,
    Ppk3,
    Ppk2,
    /// PKCS#1 for RSA, SEC1 for ECDSA.
    Pem,
    Pkcs8,
    Der,
    Pkcs12,
    Jwk,
    /// Public key only: OpenSSH line.
    PublicOpenSsh,
    /// Public key only: SubjectPublicKeyInfo PEM.
    PublicPem,
    /// Public key only: SubjectPublicKeyInfo DER.
    PublicDer,
    /// Public key only: JWK.
    PublicJwk,
    /// OpenPGP secret key, ASCII-armoured (#107), for tools that want GPG.
    OpenPgp,
}

impl Target {
    pub const ALL: [Target; 13] = [
        Target::OpenSsh,
        Target::Ppk3,
        Target::Ppk2,
        Target::Pem,
        Target::Pkcs8,
        Target::Der,
        Target::Pkcs12,
        Target::Jwk,
        Target::OpenPgp,
        Target::PublicOpenSsh,
        Target::PublicPem,
        Target::PublicDer,
        Target::PublicJwk,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Target::OpenSsh => "OpenSSH (ssh, ssh-keygen, Telepad)",
            Target::Ppk3 => "PuTTY PPK v3 (PuTTY 0.75+, WinSCP 5.20+)",
            Target::Ppk2 => "PuTTY PPK v2 (older PuTTY / WinSCP)",
            Target::Pem => "PEM (PKCS#1 RSA / SEC1 EC)",
            Target::Pkcs8 => "PKCS#8 PEM",
            Target::Der => "DER (binary PKCS#8)",
            Target::Pkcs12 => "PKCS#12 (.p12 / .pfx)",
            Target::Jwk => "JWK (JSON)",
            Target::OpenPgp => "OpenPGP / GPG (.asc)",
            Target::PublicOpenSsh => "Public key: OpenSSH line",
            Target::PublicPem => "Public key: PEM",
            Target::PublicDer => "Public key: DER",
            Target::PublicJwk => "Public key: JWK",
        }
    }

    /// File name ending for the save dialog.
    pub fn extension(self) -> &'static str {
        match self {
            Target::OpenSsh => "",
            Target::Ppk3 | Target::Ppk2 => "ppk",
            Target::Pem | Target::Pkcs8 | Target::PublicPem => "pem",
            Target::Der | Target::PublicDer => "der",
            Target::Pkcs12 => "p12",
            Target::Jwk | Target::PublicJwk => "jwk",
            Target::OpenPgp => "asc",
            Target::PublicOpenSsh => "pub",
        }
    }

    pub fn is_public(self) -> bool {
        matches!(
            self,
            Target::PublicOpenSsh | Target::PublicPem | Target::PublicDer | Target::PublicJwk
        )
    }

    /// The output can carry a passphrase (else it is written in clear).
    pub fn can_encrypt(self) -> bool {
        matches!(
            self,
            Target::OpenSsh
                | Target::Ppk3
                | Target::Ppk2
                | Target::Pkcs8
                | Target::Pkcs12
                | Target::OpenPgp
        )
    }

    /// PKCS#12 always needs a password.
    pub fn needs_passphrase(self) -> bool {
        self == Target::Pkcs12
    }
}

/// One key file found on this computer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalKey {
    pub path: PathBuf,
    pub format: Option<Format>,
    /// "Ed25519", "RSA 4096", "ECDSA P-256".
    pub kind: String,
    /// `SHA256:…` (= `ssh-keygen -lf`), when the public key is readable.
    pub fingerprint: Option<String>,
    pub comment: String,
    /// Needs a passphrase.
    pub encrypted: bool,
    /// The OpenSSH public line (`ssh-ed25519 AAAA… comment`), when known.
    pub public_line: Option<String>,
    /// `<path>.pub` exists.
    pub has_pub_file: bool,
    /// Others can read the private key (macOS / Linux mode bits).
    pub permission_warning: Option<String>,
    /// Unix seconds.
    pub modified: Option<i64>,
    /// Not readable or not a key: why.
    pub error: Option<String>,
}

pub fn pub_path(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_os_string();
    s.push(".pub");
    PathBuf::from(s)
}

// ------------------------------------------------------------------ generate

/// Key types offered by Generate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GenType {
    #[default]
    Ed25519,
    Ecdsa256,
    Ecdsa384,
    Ecdsa521,
    Rsa(u32),
}

impl GenType {
    pub fn label(self) -> String {
        match self {
            GenType::Ed25519 => "Ed25519 (recommended)".into(),
            GenType::Ecdsa256 => "ECDSA P-256".into(),
            GenType::Ecdsa384 => "ECDSA P-384".into(),
            GenType::Ecdsa521 => "ECDSA P-521".into(),
            GenType::Rsa(b) => format!("RSA {b}"),
        }
    }
    /// Default file name in `~/.ssh`.
    pub fn file_stem(self) -> &'static str {
        match self {
            GenType::Ed25519 => "id_ed25519",
            GenType::Ecdsa256 | GenType::Ecdsa384 | GenType::Ecdsa521 => "id_ecdsa",
            GenType::Rsa(_) => "id_rsa",
        }
    }
}

/// A file name for a new key that is not in `names` (the folder's files),
/// nor its `.pub`: `id_ed25519`, `id_ed25519_2`, …
pub fn next_free(dir: &Path, stem: &str, names: &BTreeSet<String>) -> PathBuf {
    let taken = |p: &Path| {
        p.file_name()
            .is_some_and(|n| names.contains(n.to_string_lossy().as_ref()))
    };
    let free = |p: &Path| !taken(p) && !taken(&pub_path(p));
    let first = dir.join(stem);
    if free(&first) {
        return first;
    }
    (2..1000)
        .map(|i| dir.join(format!("{stem}_{i}")))
        .find(|p| free(p))
        .unwrap_or_else(|| dir.join(format!("{stem}_new")))
}

/// `~` and `~/…` in the home folder `home`; anything else as it is.
pub fn expand_home(p: &str, home: &Path) -> PathBuf {
    if p == "~" {
        return home.to_path_buf();
    }
    match p.strip_prefix("~/").or_else(|| p.strip_prefix("~\\")) {
        Some("") => home.to_path_buf(),
        Some(rest) => home.join(rest),
        None => PathBuf::from(p),
    }
}

/// What is wrong with the name of a new key file, if anything.
pub fn check_new_name(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_string_lossy().to_string();
    (name.is_empty() || name.ends_with(".pub"))
        .then(|| "Give a file name (without .pub)".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_is_expanded_in_front_only() {
        let home = Path::new("/home/me");
        assert_eq!(expand_home("~", home), home);
        assert_eq!(expand_home("~/", home), home);
        assert_eq!(expand_home("~/.ssh/a", home), home.join(".ssh/a"));
        assert_eq!(expand_home("/srv/~/a", home), Path::new("/srv/~/a"));
    }
}
