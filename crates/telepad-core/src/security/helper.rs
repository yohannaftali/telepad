//! The read-only security helper (#236): `secread.sh` installed as a
//! root-owned program that takes no arguments, allowed by one sudoers line.
//!
//! Owner decision on #236: installed and removed only from a terminal the
//! user opened, after the exact commands and the helper's SHA-256 were shown
//! and Enter was pressed; sudo asks for the password. Never from a refresh or
//! in the background. A broad rule (`NOPASSWD: /bin/cat`, `find`, an editor)
//! would hand out root, so Telepad never asks for one.

use sha2::{Digest, Sha256};

use super::{Meta, SCRIPT, Severity};

pub const HELPER_PATH: &str = "/usr/local/libexec/telepad-secread";
pub const SUDOERS_PATH: &str = "/etc/sudoers.d/telepad-secread";

/// SHA-256 of helpers earlier Telepad releases installed: such a helper is
/// outdated (Warn), any other difference means it was changed (Fail). Add
/// the old hash here whenever `secread.sh` changes.
pub const KNOWN_OLD: &[&str] = &[
    // 0.9.19
    "57c2d552662aedb81bdc5c1358164c1f751d8daddd469a19d9557bc027e0fb72",
];

/// The helper as installed: `secread.sh` without carriage returns.
pub fn helper_text() -> String {
    SCRIPT.replace('\r', "")
}

/// SHA-256 (hex) of [`helper_text`].
pub fn expected_sha() -> String {
    Sha256::digest(helper_text().as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The sudoers lines for `user`: logging off for this one program (it runs
/// every round), then the rule that allows it with no arguments only.
pub fn sudoers_lines(user: &str) -> [String; 2] {
    [
        format!("Defaults!{HELPER_PATH} !syslog, !pam_session"),
        format!("{user} ALL=(root) NOPASSWD: {HELPER_PATH} \"\""),
    ]
}

/// What is wrong with an installed helper, from its own report (`via=helper`):
/// (severity, key, detail).
pub fn problems(m: &Meta) -> Vec<(Severity, String, String)> {
    let mut p = Vec::new();
    let want = expected_sha();
    if !m.sha.is_empty() && m.sha != want {
        if KNOWN_OLD.contains(&m.sha.as_str()) {
            p.push((
                Severity::Warn,
                "outdated".into(),
                "The security read helper is from an older Telepad: Set up security read access… renews it".into(),
            ));
        } else {
            p.push((
                Severity::Fail,
                "changed".into(),
                format!(
                    "{HELPER_PATH} is not the helper Telepad installs (SHA-256 {})",
                    m.sha
                ),
            ));
        }
    }
    let (mode, uid, gid) = stat(&m.self_stat);
    if !(mode == "-rwxr-xr-x" && uid == "0" && gid == "0") {
        p.push((
            Severity::Fail,
            "self".into(),
            format!("{HELPER_PATH} must be root:root 0755, is {mode} {uid}:{gid}"),
        ));
    }
    let (mode, uid, gid) = stat(&m.sudoers_stat);
    if !(mode == "-r--r-----" && uid == "0" && gid == "0") {
        p.push((
            Severity::Fail,
            "sudoers".into(),
            format!("{SUDOERS_PATH} must be root:root 0440, is {mode} {uid}:{gid}"),
        ));
    }
    let ok = sudoers_lines(&m.user);
    // The rule names the login user; `m.user` is root here, so compare the
    // shape of the rule, not the user.
    let other: Vec<&String> = m
        .sudoers_lines
        .iter()
        .filter(|l| {
            let l = l.trim();
            l != ok[0]
                && !(l.ends_with(&format!(" ALL=(root) NOPASSWD: {HELPER_PATH} \"\""))
                    && !l.contains(','))
        })
        .collect();
    if !other.is_empty() {
        p.push((
            Severity::Fail,
            "sudoers-lines".into(),
            format!(
                "{SUDOERS_PATH} holds more than the helper rule: {}",
                other
                    .iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join(" / ")
            ),
        ));
    }
    if m.version > 0 && m.version < super::SCRIPT_VERSION {
        p.push((
            Severity::Warn,
            "version".into(),
            "The security read helper is from an older Telepad".into(),
        ));
    }
    p
}

/// `-rwxr-xr-x|0|0` → (mode, uid, gid).
fn stat(s: &str) -> (&str, &str, &str) {
    let mut p = s.split('|');
    (
        p.next().unwrap_or(""),
        p.next().unwrap_or(""),
        p.next().unwrap_or(""),
    )
}

/// The interactive setup script (user-opened terminal): shows the helper,
/// its SHA-256 and every command, waits for Enter, lets sudo ask for the
/// password. Stdin is the script itself, so prompts read from /dev/tty.
pub fn setup_script() -> String {
    let mut s = String::from(SETUP_HEAD);
    s.push_str("cat > \"$TMP/helper\" <<'TPHELPEREOF'\n");
    s.push_str(&helper_text());
    s.push_str("TPHELPEREOF\n");
    s.push_str(&SETUP_TAIL.replace("@SHA@", &expected_sha()));
    s
}

const SETUP_HEAD: &str = r#"# Telepad: set up security read access (#236), run in a terminal the user opened.
# Unlike the checks this CHANGES the host: it installs a read-only helper and
# one sudoers rule, only after the user read this and pressed Enter.
set -u
U=$(id -un)
H=/usr/local/libexec/telepad-secread
S=/etc/sudoers.d/telepad-secread
TMP=$(mktemp -d) || exit 1
trap 'rm -rf "$TMP"' EXIT
"#;

const SETUP_TAIL: &str = r#"printf 'Defaults!%s !syslog, !pam_session\n%s ALL=(root) NOPASSWD: %s ""\n' "$H" "$U" "$H" >"$TMP/sudoers"
printf '%s ALL=(root) NOPASSWD: %s ""\n' "$U" "$H" >"$TMP/sudoers.plain"
sum() { sha256sum "$1" 2>/dev/null | cut -d' ' -f1; }
echo "=== Telepad: security read access for '$U' on $(hostname) ==="
echo
echo "The helper below only READS: startup entries, SSH keys of every account, processes,"
echo "connections, sudo rules (passwordless lines only), firewall state, audit results and logs."
echo "It takes no arguments and never prints /etc/shadow, private keys or process environments."
echo
printf 'Show the full helper text first? [y/N] '
read -r a </dev/tty
case "$a" in y | Y) ${PAGER:-more} "$TMP/helper" </dev/tty ;; esac
echo
echo "SHA-256 of the helper:     $(sum "$TMP/helper")"
echo "Telepad expects:           @SHA@"
echo
echo "These commands will run with sudo:"
echo "  sudo install -d -o root -g root -m 0755 /usr/local/libexec"
echo "  sudo install -o root -g root -m 0755 <helper> $H"
echo "  sudo visudo -cf <rule> && sudo install -o root -g root -m 0440 <rule> $S"
echo "with this rule:"
sed 's/^/    /' "$TMP/sudoers"
echo
printf 'Press Enter to run them (sudo will ask for your password), or Ctrl+C to cancel. '
read -r _ </dev/tty
if [ "$(sum "$TMP/helper")" != "@SHA@" ]; then
  echo "The helper does not match what Telepad sent; nothing was installed."
  printf '\nPress Enter to close. '; read -r _ </dev/tty; exit 1
fi
R="$TMP/sudoers"
if ! sudo visudo -cf "$R" </dev/tty >/dev/null 2>&1; then
  R="$TMP/sudoers.plain"
  sudo visudo -cf "$R" </dev/tty || { echo "visudo rejected the rule; nothing was installed."; printf '\nPress Enter to close. '; read -r _ </dev/tty; exit 1; }
  echo "(this sudo does not know !pam_session: the rule is installed without the logging line)"
fi
sudo install -d -o root -g root -m 0755 /usr/local/libexec </dev/tty &&
  sudo install -o root -g root -m 0755 "$TMP/helper" "$H" </dev/tty &&
  sudo install -o root -g root -m 0440 "$R" "$S" </dev/tty || {
  echo "Installing failed; see the messages above."
  printf '\nPress Enter to close. '; read -r _ </dev/tty; exit 1
}
echo
if printf 'live\n' | sudo -n "$H" >/dev/null 2>&1; then
  echo "Done: Telepad reads as root through the helper from the next round. Press Refresh in Telepad."
else
  echo "Installed, but 'sudo -n $H' still fails; check $S."
fi
printf '\nPress Enter to close. '
read -r _ </dev/tty
"#;

/// The interactive removal script.
pub fn remove_script() -> String {
    REMOVE.to_string()
}

const REMOVE: &str = r#"# Telepad: remove security read access (#236), run in a terminal the user opened.
set -u
H=/usr/local/libexec/telepad-secread
S=/etc/sudoers.d/telepad-secread
echo "=== Telepad: remove security read access on $(hostname) ==="
echo
echo "These commands will run with sudo:"
echo "  sudo rm -f $S"
echo "  sudo rm -f $H"
echo
printf 'Press Enter to run them (sudo will ask for your password), or Ctrl+C to cancel. '
read -r _ </dev/tty
sudo rm -f "$S" </dev/tty && sudo rm -f "$H" </dev/tty && echo "Removed. Telepad reads as the login user again."
printf '\nPress Enter to close. '
read -r _ </dev/tty
"#;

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

    fn good_meta() -> Meta {
        Meta {
            via: "helper".into(),
            uid: Some(0),
            user: "root".into(),
            sha: expected_sha(),
            self_stat: "-rwxr-xr-x|0|0".into(),
            sudoers_stat: "-r--r-----|0|0".into(),
            sudoers_lines: vec![
                format!("Defaults!{HELPER_PATH} !syslog, !pam_session"),
                format!("monitor ALL=(root) NOPASSWD: {HELPER_PATH} \"\""),
            ],
            version: super::super::SCRIPT_VERSION,
            ..Default::default()
        }
    }

    #[test]
    fn a_good_helper_has_no_problems() {
        assert!(
            problems(&good_meta()).is_empty(),
            "{:?}",
            problems(&good_meta())
        );
    }

    #[test]
    fn changed_owner_mode_and_extra_rules_fail() {
        let mut m = good_meta();
        m.sha = "0".repeat(64);
        m.self_stat = "-rwxrwxrwx|1000|1000".into();
        m.sudoers_lines
            .push("monitor ALL=(root) NOPASSWD: ALL".into());
        let keys: Vec<String> = problems(&m).into_iter().map(|p| p.1).collect();
        assert_eq!(keys, vec!["changed", "self", "sudoers-lines"]);
    }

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

    #[test]
    fn known_old_helpers_are_outdated_not_changed() {
        assert!(!KNOWN_OLD.contains(&expected_sha().as_str()));
    }

    #[test]
    fn setup_shows_the_hash_and_reads_enter_from_the_tty() {
        let s = setup_script();
        assert!(s.contains(&expected_sha()));
        assert!(s.contains("read -r _ </dev/tty"));
        assert!(s.contains("visudo -cf"));
        assert!(!helper_text().contains("TPHELPEREOF"));
        assert!(remove_script().contains("rm -f \"$S\""));
        let rule = &sudoers_lines("monitor")[1];
        assert!(rule.ends_with("telepad-secread \"\""), "{rule}");
    }
}
