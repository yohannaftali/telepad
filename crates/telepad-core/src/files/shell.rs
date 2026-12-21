//! One read-only `sh` script on a host, its output read line by line
//! (#253, #259). Values reach the script only as data: [`heredoc`] puts
//! each in a quoted here-document, so the shell never expands or runs it.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::collector::SshSettings;
use crate::config::HostEntry;
use crate::platform;

/// `VAR=<value>` for a script: one line, in a here-document whose quoted
/// end marker turns off every expansion.
pub fn heredoc(var: &str, value: &str, end: &str) -> Result<String, String> {
    if value.contains(['\n', '\r', '\0']) {
        return Err("A path or search cannot hold a line break".into());
    }
    if value == end {
        return Err("A value cannot be the end marker".into());
    }
    Ok(format!("{var}=$(cat <<'{end}'\n{value}\n{end}\n)\n"))
}

/// An end marker no value of this process is likely to be.
pub fn marker(tag: &str) -> String {
    format!("TP{tag}_{:x}", std::process::id() ^ 0x5eed)
}

/// How a script ended.
#[derive(Debug)]
pub struct Ran {
    pub errors: String,
    pub status: Option<ExitStatus>,
    pub cancelled: bool,
    pub timed_out: bool,
    /// `line` asked to stop.
    pub stopped: bool,
}

impl Ran {
    /// "Permission denied" lines on stderr: folders that could not be read.
    pub fn denied(&self) -> impl Iterator<Item = &str> {
        self.errors
            .lines()
            .filter(|l| l.contains("Permission denied"))
    }

    pub fn ok(&self) -> bool {
        self.status.is_some_and(|s| s.success()) || self.cancelled || self.timed_out || self.stopped
    }

    pub fn explain(&self) -> String {
        let code = self.status.and_then(|s| s.code());
        crate::collector::explain_ssh_error(&self.errors, code)
    }
}

/// Run `script` with `sh -s` over ssh; `line` gets each line of output and
/// returns false to stop. `tick` runs at least every 100 ms. Ends ssh on
/// `cancel` or after `limit`.
pub fn run(
    settings: &SshSettings,
    host: &HostEntry,
    script: &str,
    cancel: &AtomicBool,
    limit: Duration,
    line: &mut dyn FnMut(&str) -> bool,
    tick: &mut dyn FnMut(),
) -> Result<Ran, String> {
    let mut cmd = Command::new(&settings.ssh_program);
    cmd.args(settings.args(host, true))
        .args(["sh", "-s"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    platform::hide_console(&mut cmd);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("cannot start {}: {e}", settings.ssh_program.display()))?;
    if let Some(mut i) = child.stdin.take() {
        let _ = i.write_all(script.replace('\r', "").as_bytes());
    }
    let err = child.stderr.take();
    let errors = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(mut e) = err {
            let _ = e.read_to_string(&mut s);
        }
        s
    });
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    if let Some(out) = child.stdout.take() {
        std::thread::spawn(move || {
            for l in BufReader::new(out).lines() {
                let Ok(l) = l else { break };
                if tx.send(l).is_err() {
                    break;
                }
            }
        });
    }
    let start = Instant::now();
    let (mut cancelled, mut timed_out, mut stopped) = (false, false, false);
    loop {
        if cancel.load(Ordering::Relaxed) {
            cancelled = true;
        } else if start.elapsed() > limit {
            timed_out = true;
        }
        if cancelled || timed_out || stopped {
            let _ = child.kill();
            break;
        }
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(l) => stopped = !line(&l),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
        tick();
    }
    let status = child.wait().ok();
    Ok(Ran {
        errors: errors.join().unwrap_or_default(),
        status,
        cancelled,
        timed_out,
        stopped,
    })
}

/// `nice` / `timeout` when the host has them, then the command.
pub const SLOW: &str = r#"P=""; command -v nice >/dev/null 2>&1 && P="nice -n 10"
T=""; command -v timeout >/dev/null 2>&1 && T="timeout $TL"
"#;
