//! Optional rsync mode: only when `rsync` runs on this computer and on the
//! host. Copies go through Telepad's ssh config (`-e "ssh -F …"`) and every
//! run can be previewed with `--dry-run`.

use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use super::error::FileError;
use crate::collector::{SshSettings, pipe_reader};
use crate::config::HostEntry;
use crate::platform;

/// `Ok(())` when rsync can be used here, else why not.
pub fn local_available() -> Result<(), String> {
    let mut c = Command::new("rsync");
    c.arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    platform::hide_console(&mut c);
    match c.status() {
        Ok(s) if s.success() => Ok(()),
        _ => Err("rsync is not installed on this computer".into()),
    }
}

/// Read-only check on the host.
pub const REMOTE_CHECK: &str =
    "command -v rsync >/dev/null 2>&1 && echo TELEPAD-RSYNC yes || echo TELEPAD-RSYNC no\n";

pub fn remote_has(out: &str) -> bool {
    out.lines().any(|l| l.trim() == "TELEPAD-RSYNC yes")
}

/// Single-quote for rsync's `-e` string (rsync splits it like a shell).
fn q(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// The `-e` command: ssh with Telepad's config and batch options.
pub fn ssh_command(settings: &SshSettings, host: &HostEntry) -> String {
    let mut parts = vec![
        q(&settings.ssh_program.display().to_string()),
        "-F".into(),
        q(&settings.config_path.display().to_string()),
        "-o".into(),
        "BatchMode=yes".into(),
        "-o".into(),
        format!("ConnectTimeout={}", settings.connect_timeout.as_secs()),
    ];
    if host.identity_file.is_none()
        && let Some(id) = &settings.fallback_identity
    {
        parts.extend(["-i".into(), q(&id.display().to_string())]);
    }
    parts.join(" ")
}

/// rsync arguments. `sources` are copied *into* `dest_dir` (keeps their
/// names); `--protect-args` keeps remote names away from the remote shell.
pub fn args(
    settings: &SshSettings,
    host: &HostEntry,
    upload: bool,
    sources: &[String],
    dest_dir: &str,
    dry_run: bool,
    opts: &super::transfer::Options,
) -> Vec<String> {
    let mut a = vec![
        "-a".to_string(),
        "--protect-args".into(),
        "--itemize-changes".into(),
        "--human-readable".into(),
        "-e".into(),
        ssh_command(settings, host),
    ];
    if dry_run {
        a.push("--dry-run".into());
    }
    // Transfer settings (#131): rsync copies bytes as they are (no Text mode).
    if opts.newer_only {
        a.push("--update".into());
    }
    for p in &opts.exclude {
        a.push(format!("--exclude={p}/"));
    }
    a.push("--".into());
    let remote = |p: &str| format!("{}:{p}", host.alias);
    let dir = if dest_dir.ends_with('/') {
        dest_dir.to_string()
    } else {
        format!("{dest_dir}/")
    };
    if upload {
        a.extend(sources.iter().cloned());
        a.push(remote(&dir));
    } else {
        a.extend(sources.iter().map(|s| remote(s)));
        a.push(dir);
    }
    a
}

/// Changed paths from `--itemize-changes` output (`>f+++++++++ name`).
pub fn itemized(out: &str) -> Vec<String> {
    out.lines()
        .filter_map(|l| {
            let (code, name) = l.split_once(' ')?;
            (code.len() >= 9 && !code.starts_with('.')).then(|| name.trim().to_string())
        })
        .filter(|n| !n.is_empty())
        .collect()
}

/// Whether the host has rsync (read-only check).
pub fn remote_available(settings: &SshSettings, host: &HostEntry) -> Result<(), String> {
    let (out, err, code) = crate::collector::run_script(settings, host, REMOTE_CHECK)?;
    if remote_has(&out) {
        Ok(())
    } else if code == Some(0) {
        Err("rsync is not installed on the host".into())
    } else {
        Err(crate::collector::explain_ssh_error(&err, code))
    }
}

/// rsync processes running now; closing Telepad waits for them to stop.
static RUNNING: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());

struct Running;

impl Running {
    fn start() -> Self {
        *RUNNING.0.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        Running
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        *RUNNING.0.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
        RUNNING.1.notify_all();
    }
}

/// On exit, after every cancel flag is set: until no rsync runs, at most
/// `limit`. A child process outlives the program that started it.
pub fn wait_stopped(limit: Duration) {
    let n = RUNNING.0.lock().unwrap_or_else(PoisonError::into_inner);
    let _ = RUNNING.1.wait_timeout_while(n, limit, |n| *n > 0);
}

/// Run rsync; returns the changed paths (`--itemize-changes`). Setting
/// `cancel` stops it (#314).
pub fn run(args: &[String], cancel: &AtomicBool) -> Result<Vec<String>, FileError> {
    let mut c = Command::new("rsync");
    c.args(args);
    let (status, out, err) = run_until(c, cancel)?;
    if status.success() {
        Ok(itemized(&out))
    } else {
        Err(FileError::after(
            cancel,
            format!("rsync failed: {}", err.trim()),
        ))
    }
}

/// Run `c` to its end or until `cancel` is set. Its output is read while it
/// runs: a full pipe would hold it up.
fn run_until(
    mut c: Command,
    cancel: &AtomicBool,
) -> Result<(ExitStatus, String, String), FileError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(FileError::Cancelled);
    }
    c.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    platform::hide_console(&mut c);
    let _running = Running::start();
    let mut child = c.spawn().map_err(|e| format!("cannot start rsync: {e}"))?;
    // This computer's own rsync: no limit, it would stop at a closed pipe.
    let out = pipe_reader(child.stdout.take(), u64::MAX);
    let err = pipe_reader(child.stderr.take(), u64::MAX);
    let status = loop {
        if cancel.load(Ordering::Relaxed) {
            platform::stop_process(&mut child);
            return Err(FileError::Cancelled);
        }
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => thread::sleep(Duration::from_millis(50)),
            Err(e) => {
                platform::stop_process(&mut child);
                return Err(format!("rsync: {e}").into());
            }
        }
    };
    Ok((status, out.finish().0, err.finish().0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::Instant;

    fn shell(windows: &str, unix: &str) -> Command {
        let (sh, flag, line) = if cfg!(windows) {
            ("cmd", "/c", windows)
        } else {
            ("sh", "-c", unix)
        };
        let mut c = Command::new(sh);
        c.args([flag, line]);
        c
    }

    /// #314: cancel ends the program and what it started, within a second.
    #[test]
    fn cancel_stops_a_running_program() {
        let mark = std::env::temp_dir().join(format!("telepad-314-{}", std::process::id()));
        let _ = std::fs::remove_file(&mark);
        let mut c = shell(
            "ping -n 4 127.0.0.1 >nul & echo late> \"%MARK%\"",
            "sleep 3; echo late > \"$MARK\"",
        );
        c.env("MARK", &mark);
        let cancel = AtomicBool::new(false);
        let took = thread::scope(|s| {
            let job = s.spawn(|| {
                let r = run_until(c, &cancel);
                (r, Instant::now())
            });
            thread::sleep(Duration::from_millis(300));
            let at = Instant::now();
            cancel.store(true, Ordering::Relaxed);
            let (r, end) = job.join().unwrap();
            assert_eq!(r.unwrap_err(), FileError::Cancelled);
            end - at
        });
        eprintln!("stopped after {took:?}");
        assert!(took < Duration::from_secs(3), "{took:?}");
        thread::sleep(Duration::from_millis(3500));
        assert!(!mark.exists(), "it went on");
    }

    /// More output than a pipe holds.
    #[test]
    fn a_long_list_is_read_while_it_runs() {
        let c = shell(
            "for /l %i in (1,1,9000) do @echo f.st...... made-up/file-%i",
            "i=0; while [ $i -lt 9000 ]; do i=$((i+1)); echo \"f.st...... made-up/file-$i\"; done",
        );
        let (status, out, _) = run_until(c, &AtomicBool::new(false)).unwrap();
        assert!(status.success());
        assert_eq!(out.lines().count(), 9000);
    }

    #[test]
    fn builds_rsync_arguments() {
        let mut s = SshSettings::new(PathBuf::from("/home/me/my telepad/telepad.ssh_config"));
        s.ssh_program = PathBuf::from("/usr/bin/ssh");
        let h = HostEntry::new("web1".parse().unwrap());
        let opts = super::super::transfer::Options {
            newer_only: true,
            exclude: vec!["node_modules".into()],
            ..Default::default()
        };
        let up = args(&s, &h, true, &["/tmp/site".into()], "/srv/www", true, &opts);
        assert!(up.contains(&"--update".to_string()));
        assert!(up.contains(&"--exclude=node_modules/".to_string()));
        assert_eq!(
            up[up.iter().position(|a| a == "-e").unwrap() + 1],
            "'/usr/bin/ssh' -F '/home/me/my telepad/telepad.ssh_config' -o BatchMode=yes -o ConnectTimeout=8"
        );
        assert!(
            up.contains(&"--dry-run".to_string()) && up.contains(&"--protect-args".to_string())
        );
        assert_eq!(
            &up[up.len() - 2..],
            &["/tmp/site".to_string(), "web1:/srv/www/".into()]
        );
        let down = args(
            &s,
            &h,
            false,
            &["/srv/a b.log".into()],
            "/tmp/in",
            false,
            &Default::default(),
        );
        assert!(!down.contains(&"--update".to_string()));
        assert_eq!(
            &down[down.len() - 2..],
            &["web1:/srv/a b.log".to_string(), "/tmp/in/".into()]
        );
        assert!(!down.contains(&"--dry-run".to_string()));
    }

    #[test]
    fn reads_remote_check_and_itemized_output() {
        assert!(remote_has("TELEPAD-RSYNC yes\n"));
        assert!(!remote_has("TELEPAD-RSYNC no\n"));
        assert_eq!(
            itemized(
                "sending incremental file list\n>f+++++++++ site/index.html\ncd+++++++++ site/img/\n.d..t...... site/\n"
            ),
            vec!["site/index.html".to_string(), "site/img/".into()]
        );
    }
}
