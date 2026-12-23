//! List the keys in the login user's `~/.ssh/authorized_keys` (read-only, #78)
//! and add or revoke one SSH public key there on many hosts at once. This is the one in-app action that changes a remote
//! host (owner decision on #49): the app runs it only after the user typed the
//! confirmation word, never from a refresh.

pub use telepad_domain::authorized_keys::*;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use crate::caught;
use crate::collector::{SshSettings, explain_ssh_error, run_script};
use crate::config::{Access, HostEntry};

/// Public keys this computer may log in to `host` with: the `.pub` next to its
/// IdentityFile, the fallback key, and the default `~/.ssh/id_*` keys. A key
/// without a `.pub` file gets its public key from the private key (#126;
/// OpenSSH keys hold it unencrypted even with a passphrase).
pub fn login_keys(settings: &SshSettings, host: &HostEntry) -> Vec<(String, PublicKey)> {
    let mut paths = Vec::new();
    if let Some(id) = &host.identity_file {
        paths.push(crate::expand_home(id));
    }
    if let Some(id) = &settings.fallback_identity {
        paths.push(id.clone());
    }
    for name in [
        "id_ed25519",
        "id_ecdsa",
        "id_rsa",
        "id_ed25519_sk",
        "id_ecdsa_sk",
    ] {
        paths.push(crate::expand_home(&format!("~/.ssh/{name}")));
    }
    paths
        .into_iter()
        .filter_map(|p| {
            let pub_path = crate::local_keys::pub_path(&p);
            if let Ok(text) = std::fs::read_to_string(&pub_path) {
                let key = PublicKey::parse(text.lines().next()?).ok()?;
                return Some((pub_path.display().to_string(), key));
            }
            if !p.is_file() {
                return None;
            }
            let line = crate::local_keys::inspect(&p).public_line?;
            let key = PublicKey::parse(&line).ok()?;
            Some((p.display().to_string(), key))
        })
        .collect()
}

/// Run `action` for `key` on one host (blocks up to the ssh timeout).
pub fn apply(
    settings: &SshSettings,
    host: &HostEntry,
    action: KeyAction,
    key: &PublicKey,
    group: Option<&str>,
) -> KeyOutcome {
    if host.access == Access::Rdp {
        return KeyOutcome::Refused("RDP-only host, no SSH".into());
    }
    if action == KeyAction::Revoke
        && let Some((path, _)) = login_keys(settings, host)
            .into_iter()
            .find(|(_, k)| k.same_key(key))
    {
        return KeyOutcome::Refused(format!("Telepad logs in with this key ({path})"));
    }
    match run_script(settings, host, &script(action, key, group)) {
        Ok((out, err, code)) => {
            parse_result(&out).unwrap_or_else(|| KeyOutcome::Failed(explain_ssh_error(&err, code)))
        }
        Err(e) => KeyOutcome::Failed(e),
    }
}

/// Run `action` on every host, at most `workers` at a time; `done` gets each
/// host's alias and result as soon as it is known.
pub fn apply_all(
    settings: &SshSettings,
    hosts: &[HostEntry],
    action: KeyAction,
    key: &PublicKey,
    group: Option<&str>,
    workers: usize,
    done: impl Fn(String, KeyOutcome) + Sync,
) {
    let next = AtomicUsize::new(0);
    thread::scope(|s| {
        for _ in 0..workers.clamp(1, hosts.len().max(1)) {
            s.spawn(|| {
                while let Some(h) = hosts.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let r = caught(|| Ok(apply(settings, h, action, key, group)));
                    done(h.alias.to_string(), r.unwrap_or_else(KeyOutcome::Failed));
                }
            });
        }
    });
}

/// List the keys authorized on one host (read-only; blocks up to the ssh timeout).
pub fn list(settings: &SshSettings, host: &HostEntry) -> Result<HostKeys, String> {
    if host.access == Access::Rdp {
        return Err("RDP-only host, no SSH".into());
    }
    let (out, err, code) = run_script(settings, host, list_script())?;
    let mut keys = match parse_list(&out) {
        Ok(k) => k,
        Err(e) if out.contains("TELEPAD-AK") => return Err(e),
        Err(_) => return Err(explain_ssh_error(&err, code)),
    };
    keys.login = login_keys(settings, host)
        .iter()
        .map(|(_, k)| k.fingerprint())
        .collect();
    Ok(keys)
}

/// [`list`] on every host, at most `workers` at a time.
pub fn list_all(
    settings: &SshSettings,
    hosts: &[HostEntry],
    workers: usize,
    done: impl Fn(String, Result<HostKeys, String>) + Sync,
) {
    let next = AtomicUsize::new(0);
    thread::scope(|s| {
        for _ in 0..workers.clamp(1, hosts.len().max(1)) {
            s.spawn(|| {
                while let Some(h) = hosts.get(next.fetch_add(1, Ordering::Relaxed)) {
                    done(h.alias.to_string(), caught(|| list(settings, h)));
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collector::base64;
    use std::io::Write;
    use std::process::{Command, Stdio};

    /// A made-up ed25519 public key (32 bytes of `fill`), never a real one.
    fn fake_key(fill: u8, comment: &str) -> String {
        let mut data = Vec::new();
        data.extend_from_slice(&11u32.to_be_bytes());
        data.extend_from_slice(b"ssh-ed25519");
        data.extend_from_slice(&32u32.to_be_bytes());
        data.extend_from_slice(&[fill; 32]);
        format!("ssh-ed25519 {} {comment}", base64(&data))
            .trim_end()
            .to_string()
    }

    #[test]
    fn script_adds_into_a_group() {
        let home = std::env::temp_dir().join(format!("telepad-home-g-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join(".ssh")).unwrap();
        let file = home.join(".ssh").join("authorized_keys");
        let (a, b, c) = (
            fake_key(1, "loose"),
            fake_key(2, "ana"),
            fake_key(3, "dev1"),
        );
        std::fs::write(
            &file,
            format!("{a}\n# maintainer\n{b}\n\n# developer\n{c}\n"),
        )
        .unwrap();
        let k1 = PublicKey::parse(&fake_key(7, "maint2")).unwrap();
        let Some(r) = run_local_group(&home, KeyAction::Add, &k1, Some("maintainer")) else {
            return; // no local sh
        };
        assert_eq!(r, KeyOutcome::Added);
        let k2 = PublicKey::parse(&fake_key(8, "ops1")).unwrap();
        run_local_group(&home, KeyAction::Add, &k2, Some("ops"));
        let k3 = PublicKey::parse(&fake_key(9, "nogroup")).unwrap();
        run_local_group(&home, KeyAction::Add, &k3, None);
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            format!(
                "{a}\n{}\n# maintainer\n{b}\n{}\n\n# developer\n{c}\n# ops\n{}\n",
                k3.line(),
                k1.line(),
                k2.line()
            )
        );
        let groups: Vec<Option<String>> =
            parse_authorized_keys(&std::fs::read_to_string(&file).unwrap())
                .keys
                .into_iter()
                .map(|k| k.group)
                .collect();
        assert_eq!(
            groups,
            [
                None,
                None,
                Some("maintainer".into()),
                Some("maintainer".into()),
                Some("developer".into()),
                Some("ops".into())
            ]
        );
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn rdp_hosts_and_the_login_key_are_refused() {
        let s = SshSettings::new("missing-config".into());
        let key = PublicKey::parse(&fake_key(3, "")).unwrap();
        let mut rdp = HostEntry::new("win01".parse().unwrap());
        rdp.access = Access::Rdp;
        assert!(matches!(
            apply(&s, &rdp, KeyAction::Add, &key, None),
            KeyOutcome::Refused(_)
        ));

        let dir = std::env::temp_dir().join(format!("telepad-keys-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let id = dir.join("id_test");
        std::fs::write(id.with_extension("pub"), fake_key(3, "telepad@example.com")).unwrap();
        let mut host = HostEntry::new("web01".parse().unwrap());
        host.identity_file = Some(id.display().to_string());
        let found = login_keys(&s, &host);
        assert!(found.iter().any(|(_, k)| k.same_key(&key)));
        // Refused before any ssh is started.
        assert!(matches!(
            apply(&s, &host, KeyAction::Revoke, &key, None),
            KeyOutcome::Refused(why) if why.contains("logs in with this key")
        ));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_login_key_without_pub_file_is_read_from_the_private_key() {
        use ssh_key::private::{Ed25519Keypair, Ed25519PrivateKey, KeypairData};
        let kp = Ed25519Keypair::from(Ed25519PrivateKey::from_bytes(&[7u8; 32]));
        let private =
            ssh_key::PrivateKey::new(KeypairData::Ed25519(kp), "nopub@example.com").unwrap();
        let text = private.to_openssh(ssh_key::LineEnding::LF).unwrap();
        let want = PublicKey::parse(&private.public_key().to_openssh().unwrap()).unwrap();

        let dir = std::env::temp_dir().join(format!("telepad-nopub-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let id = dir.join("id_nopub");
        std::fs::write(&id, text.as_bytes()).unwrap();
        let s = SshSettings::new("missing-config".into());
        let mut host = HostEntry::new("web01".parse().unwrap());
        host.identity_file = Some(id.display().to_string());
        let found = login_keys(&s, &host);
        let hit = found.iter().find(|(_, k)| k.same_key(&want));
        assert!(hit.is_some(), "{found:?}");
        assert_eq!(hit.unwrap().0, id.display().to_string());
        // The lockout guard covers it.
        assert!(matches!(
            apply(&s, &host, KeyAction::Revoke, &want, None),
            KeyOutcome::Refused(why) if why.contains("logs in with this key")
        ));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Run the remote script with the local sh against a temporary HOME
    /// (skipped where there is no sh). Returns the script's result.
    fn run_local(home: &std::path::Path, action: KeyAction, key: &PublicKey) -> Option<KeyOutcome> {
        run_local_group(home, action, key, None)
    }

    fn run_local_group(
        home: &std::path::Path,
        action: KeyAction,
        key: &PublicKey,
        group: Option<&str>,
    ) -> Option<KeyOutcome> {
        let mut child = Command::new("sh")
            .arg("-s")
            .env("HOME", home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .ok()?;
        child
            .stdin
            .take()?
            .write_all(script(action, key, group).as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        Some(parse_result(&text).unwrap_or_else(|| {
            panic!("no result: {text} {}", String::from_utf8_lossy(&out.stderr))
        }))
    }

    #[test]
    fn script_adds_and_revokes_without_touching_other_lines() {
        let home = std::env::temp_dir().join(format!("telepad-home-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let key = PublicKey::parse(&fake_key(9, "bob@example.com")).unwrap();
        let other = fake_key(5, "carol@example.com");
        let file = home.join(".ssh").join("authorized_keys");

        // No ~/.ssh yet: created with the key.
        let Some(first) = run_local(&home, KeyAction::Add, &key) else {
            return; // no local sh
        };
        assert_eq!(first, KeyOutcome::Added);
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            format!("{}\n", key.line())
        );

        // Existing file without a final newline; key already there with options.
        std::fs::write(
            &file,
            format!(
                "# team keys\n{other}\nfrom=\"192.0.2.0/24\" {} old comment",
                key.kind.clone() + " " + &key.blob
            ),
        )
        .unwrap();
        assert_eq!(
            run_local(&home, KeyAction::Add, &key),
            Some(KeyOutcome::AlreadyPresent)
        );
        assert_eq!(
            run_local(&home, KeyAction::Revoke, &key),
            Some(KeyOutcome::Removed(1))
        );
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            format!("# team keys\n{other}\n")
        );
        assert_eq!(
            run_local(&home, KeyAction::Revoke, &key),
            Some(KeyOutcome::NotPresent)
        );

        // Appended after a last line without newline; nothing left behind.
        std::fs::write(&file, &other).unwrap();
        assert_eq!(
            run_local(&home, KeyAction::Add, &key),
            Some(KeyOutcome::Added)
        );
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            format!("{other}\n{}\n", key.line())
        );
        let leftovers = std::fs::read_dir(home.join(".ssh")).unwrap().count();
        assert_eq!(leftovers, 1, "only authorized_keys");
        std::fs::remove_dir_all(&home).unwrap();
    }
}
