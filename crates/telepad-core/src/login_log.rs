//! Log info page (#126): SSH logins of one host from its systemd journal.
//!
//! Read-only: one SSH call runs `journalctl` **without sudo** (the login user
//! needs read access to the system journal: root, or the `systemd-journal`,
//! `adm` (Debian / Ubuntu) or `wheel` (Fedora / RHEL) group) and `cat`s the
//! login user's `authorized_keys` so fingerprints get names. Giving that
//! access is the user's own step in a terminal ([`register_script`] /
//! [`unregister_script`]: the exact `sudo` command, run after Enter).

pub use telepad_domain::login_log::*;

use crate::authorized_keys::{self};
use crate::collector::{SshSettings, explain_ssh_error, run_script};
use crate::config::{Access, HostEntry};
/// A read may take this long: a public host's journal can hold close to a
/// million sshd lines a month (password attacks), which journalctl needs
/// a minute or two to go through. It runs in the background, on request.
pub const READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(180);

/// Read the logins of one host (read-only; blocks up to the ssh timeout).
pub fn read(settings: &SshSettings, host: &HostEntry) -> Result<LoginLog, String> {
    if host.access == Access::Rdp {
        return Err("RDP-only host, no SSH".into());
    }
    let mut settings = settings.clone();
    settings.total_timeout = settings.total_timeout.max(READ_TIMEOUT);
    let (out, err, code) = run_script(&settings, host, &script())?;
    if !out.contains("TELEPAD-LOG") {
        return Err(explain_ssh_error(&err, code));
    }
    let mut log = parse(&out);
    log.own = authorized_keys::login_keys(&settings, host)
        .iter()
        .map(|(path, k)| {
            let file = std::path::Path::new(path)
                .file_name()
                .map(|f| f.to_string_lossy().trim_end_matches(".pub").to_string())
                .unwrap_or_default();
            let name = if k.comment.is_empty() {
                file
            } else {
                format!("{file} — {}", k.comment)
            };
            (k.fingerprint(), name)
        })
        .collect();
    if let Ok(k) = &mut log.keys {
        k.login = log.own.iter().map(|(fp, _)| fp.clone()).collect();
    }
    Ok(log)
}

/// Interactive ssh for Register (`true`) / Unregister: the terminal shows
/// the exact command and runs it only after Enter.
pub fn terminal_args(settings: &SshSettings, host: &HostEntry, register: bool) -> Vec<String> {
    let script = if register {
        register_script()
    } else {
        unregister_script()
    };
    crate::collector::terminal_script_args(settings, host, &script)
}

/// Terminal script for **Register Systemd Journal**: shows the exact command
/// for the login user, runs it after Enter, sudo asks for the password.
pub fn register_script() -> String {
    access_script(
        "Register Systemd Journal",
        "Lets this user read the system journal (SSH logins) without sudo. Reading only: no root, logs cannot be changed. Takes effect on the next login.",
        "sudo usermod -aG systemd-journal",
        "\"$U\"",
        "",
    )
}

/// Terminal script for **Unregister**: removes the user from the group.
pub fn unregister_script() -> String {
    access_script(
        "Unregister Systemd Journal",
        "Removes this user from the systemd-journal group. Takes effect on the next login.",
        "sudo gpasswd -d",
        "\"$U\"",
        " systemd-journal",
    )
}

fn access_script(title: &str, what: &str, cmd: &str, user: &str, tail: &str) -> String {
    let q = crate::platform::shell_quote;
    format!(
        r#"U=$(id -un)
echo {title}
echo
echo {what}
echo
if ! grep -q '^systemd-journal:' /etc/group 2>/dev/null; then
  echo 'This host has no systemd-journal group (no systemd?): nothing to do.'
  printf 'Press Enter to close. '
  read _ </dev/tty
  exit 1
fi
echo 'Command:'
printf '  %s %s%s\n\n' {cmd} "$U" {tail}
printf 'Press Enter to run it, or Ctrl+C to cancel. '
read _ </dev/tty
{cmd_raw} {user}{tail_raw} </dev/tty
rc=$?
echo
if [ "$rc" = 0 ]; then echo 'Done. Click Refresh on the Log info page in Telepad.'; fi
printf 'Finished (exit %s). Press Enter to close. ' "$rc"
read _ </dev/tty
"#,
        title = q(&format!("=== Telepad: {title} ===")),
        what = q(what),
        cmd = q(cmd),
        tail = q(tail),
        cmd_raw = cmd,
        tail_raw = tail,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scripts_are_read_only_and_valid_sh() {
        let s = script();
        assert!(!s.contains("sudo"), "reading never uses sudo");
        assert!(s.contains("-t sshd -t sshd-session"));
        assert!(s.contains(&format!("--since \"-{DAYS}d\"")));
        assert!(s.contains(&format!("tail -n {LIMIT}")));
        assert!(s.contains("TELEPAD-AK begin"));
        let r = register_script();
        assert!(r.contains("sudo usermod -aG systemd-journal \"$U\" </dev/tty"));
        assert!(
            r.contains("read _ </dev/tty\nsudo usermod"),
            "runs only after Enter"
        );
        let u = unregister_script();
        assert!(u.contains("sudo gpasswd -d \"$U\" systemd-journal </dev/tty"));
        for sh in [s, r, u] {
            if let Ok(out) = std::process::Command::new("sh")
                .args(["-n", "-c", &sh])
                .output()
            {
                assert!(
                    out.status.success(),
                    "{}",
                    String::from_utf8_lossy(&out.stderr)
                );
            }
        }
    }
}
