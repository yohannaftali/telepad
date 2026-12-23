//! Signed releases (#316): a release carries `SHA256SUMS`, the SHA-256 of each
//! of its files, and `SHA256SUMS.minisig`, its signature. The private keys are
//! kept by the maintainer, outside GitHub; the public ones are built in here.
//! File names hold the version, so an older signed list says nothing about a
//! newer release.

use minisign_verify::{PublicKey, Signature};

/// The files of a release, one `<sha-256>  <name>` line each.
pub const SUMS: &str = "SHA256SUMS";
pub const SUMS_SIGNATURE: &str = "SHA256SUMS.minisig";

/// A release may be signed by either: the second key is kept offline, for when
/// the first is lost.
pub const RELEASE_KEYS: [&str; 2] = [
    include_str!("keys/release.pub"),
    include_str!("keys/release-spare.pub"),
];

/// Why a download is not installed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SignError {
    #[error("this release is not signed; nothing was changed")]
    Missing,
    #[error("the release's signature cannot be read; nothing was changed")]
    Unreadable,
    #[error("the release is signed with a key this Telepad does not know; nothing was changed")]
    UnknownKey,
    #[error("the release's signature does not match its files; nothing was changed")]
    Altered,
    #[error("the release's signed list does not name {0}; nothing was changed")]
    NotListed(String),
}

/// The SHA-256 of `file` from `sums`, once `signature` proves that the owner of
/// one of `keys` signed exactly this list.
pub fn signed_sha256(
    keys: &[&str],
    sums: &[u8],
    signature: &str,
    file: &str,
) -> Result<String, SignError> {
    let signature = Signature::decode(signature).map_err(|_| SignError::Unreadable)?;
    let mut result = Err(SignError::UnknownKey);
    for key in keys.iter().filter_map(|k| PublicKey::decode(k).ok()) {
        match key.verify(sums, &signature, false) {
            Ok(()) => {
                result = Ok(());
                break;
            }
            Err(minisign_verify::Error::UnexpectedKeyId) => {}
            Err(_) => result = Err(SignError::Altered),
        }
    }
    result?;
    std::str::from_utf8(sums)
        .ok()
        .and_then(|text| {
            text.lines().find_map(|l| {
                let (hash, name) = l.split_once("  ")?;
                let valid = hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit());
                (valid && name == file).then(|| hash.to_ascii_lowercase())
            })
        })
        .ok_or_else(|| SignError::NotListed(file.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &[u8] = include_bytes!("../tests/fixtures/update/SHA256SUMS");
    const KEY_A: &str = include_str!("../tests/fixtures/update/test-a.pub");
    const KEY_B: &str = include_str!("../tests/fixtures/update/test-b.pub");
    const BY_A: &str = include_str!("../tests/fixtures/update/signed-by-a.minisig");
    const BY_B: &str = include_str!("../tests/fixtures/update/signed-by-b.minisig");
    const ZIP: &str = "telepad-99.0.0-windows-x86_64.zip";

    #[test]
    fn either_key_signs_a_release() {
        for by in [BY_A, BY_B] {
            assert_eq!(
                signed_sha256(&[KEY_A, KEY_B], LIST, by, ZIP).as_deref(),
                Ok("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
            );
        }
    }

    #[test]
    fn a_foreign_or_unreadable_signature_is_refused() {
        assert_eq!(
            signed_sha256(&[KEY_A], LIST, BY_B, ZIP),
            Err(SignError::UnknownKey)
        );
        assert_eq!(
            signed_sha256(&[], LIST, BY_A, ZIP),
            Err(SignError::UnknownKey)
        );
        for bad in ["", "Not Found", &BY_A[..80]] {
            assert_eq!(
                signed_sha256(&[KEY_A], LIST, bad, ZIP),
                Err(SignError::Unreadable)
            );
        }
    }

    #[test]
    fn an_altered_list_or_signature_is_refused() {
        let mut list = LIST.to_vec();
        list[0] = b'c';
        assert_eq!(
            signed_sha256(&[KEY_A], &list, BY_A, ZIP),
            Err(SignError::Altered)
        );
        // The signed comment belongs to the signature too.
        let comment = BY_A.replace("Telepad 99.0.0", "Telepad 99.0.1");
        assert_ne!(comment, BY_A);
        assert_eq!(
            signed_sha256(&[KEY_A], LIST, &comment, ZIP),
            Err(SignError::Altered)
        );
    }

    #[test]
    fn an_older_signed_list_does_not_cover_a_newer_file() {
        let newer = "telepad-99.0.1-windows-x86_64.zip";
        assert_eq!(
            signed_sha256(&[KEY_A], LIST, BY_A, newer),
            Err(SignError::NotListed(newer.into()))
        );
    }

    #[test]
    fn two_different_release_keys_are_built_in() {
        let keys = RELEASE_KEYS.map(|k| PublicKey::decode(k).expect("a release key is missing"));
        assert_ne!(keys[0], keys[1]);
        for test_key in [KEY_A, KEY_B] {
            assert!(!keys.contains(&PublicKey::decode(test_key).unwrap()));
        }
    }
}
