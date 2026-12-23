//! Runs the remote script over the system OpenSSH client on worker threads.

pub use telepad_domain::collector::*;

use crate::caught;
use crate::config::{Access, HostEntry};
use crate::model::HostReport;
use crate::{parse, platform};
use std::collections::{HashSet, VecDeque};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};
pub(crate) use telepad_domain::shell::base64;

const SCRIPT: &str = include_str!("script.sh");

/// The remote script with the scope's tier switches in front.
pub fn script(scope: Scope) -> String {
    let on = |b: bool| if b { "1" } else { "" };
    format!(
        "TP_STATIC={}\nTP_SLOW={}\n{}",
        on(scope.static_info),
        on(scope.slow),
        SCRIPT.replace("#@SECREAD@", &crate::security::collect_block())
    )
}

/// Ping, then (when `port` and ping got no reply) the SSH port.
pub fn reach(host: &HostEntry, port: bool, timeout: Duration) -> Reach {
    if host.is_proxied() {
        return Reach::Indirect;
    }
    let target = reach_target(host);
    if let Some(ms) = platform::ping(target, Duration::from_secs(2)) {
        return Reach::Ping(ms);
    }
    if port && tcp_open(target, ssh_port(host), timeout).is_ok() {
        return Reach::Port;
    }
    Reach::Silent
}
const BMC_SETUP: &str = include_str!("bmc_setup.sh");

/// Interactive ssh (with a tty) that shows `bmc_setup.sh`, waits for Enter and
/// runs it, so sudo can ask for the password. The script travels base64-encoded
/// as plain arguments (no spaces, quotes, `;` or `%`), so it passes unchanged
/// through Windows Terminal / `cmd start` and the remote login shell.
pub fn bmc_setup_args(settings: &SshSettings, host: &HostEntry) -> Vec<String> {
    terminal_script_args(settings, host, BMC_SETUP)
}

/// Interactive ssh for a Docker action: the terminal shows the exact command
/// and runs it only after Enter (see `docker_actions`).
pub fn docker_action_args(
    settings: &SshSettings,
    host: &HostEntry,
    plan: &crate::docker_actions::Plan,
) -> Vec<String> {
    terminal_script_args(settings, host, &plan.script())
}

/// Interactive ssh that installs (`install`) or removes the read-only
/// security helper of #236: the terminal shows the commands and the helper's
/// SHA-256 and runs them after Enter. The script travels gzip + base64.
pub fn security_helper_args(
    settings: &SshSettings,
    host: &HostEntry,
    install: bool,
) -> Vec<String> {
    use crate::security::helper::{gzip, remove_script, setup_script};
    let script = if install {
        setup_script()
    } else {
        remove_script()
    };
    let mut a = settings.args(host, false);
    a.insert(0, "-t".into());
    a.extend(
        [
            "echo",
            &base64(&gzip(script.replace('\r', "").as_bytes())),
            "|",
            "base64",
            "-d",
            "|",
            "gzip",
            "-dc",
            "|",
            "sh",
        ]
        .map(String::from),
    );
    a
}

/// Run a security job (#237 integrity, #240 appscan, #238 hunt, #239
/// logs) with its own time limit; the raw output of `secread.sh`.
pub fn run_security_job(
    settings: &SshSettings,
    host: &HostEntry,
    mode: &str,
    data: &[String],
) -> Result<String, String> {
    let mut s = settings.clone();
    s.total_timeout = Duration::from_secs(match mode {
        "integrity" => 360,
        "appscan" | "hunt" => 300,
        "certs" => 240,
        "logs" => 180,
        _ => 60,
    });
    match run_script(&s, host, &crate::security::job_script(mode, data)) {
        Ok((out, _, _)) if out.contains("===SECMETA===") => Ok(out),
        Ok((_, err, code)) => Err(explain_ssh_error(&err, code)),
        Err(e) => Err(e),
    }
}

pub(crate) fn terminal_script_args(
    settings: &SshSettings,
    host: &HostEntry,
    script: &str,
) -> Vec<String> {
    let mut a = settings.args(host, false);
    a.insert(0, "-t".into());
    let script = script.replace('\r', "");
    a.extend(
        [
            "echo",
            &base64(script.as_bytes()),
            "|",
            "base64",
            "-d",
            "|",
            "sh",
        ]
        .map(String::from),
    );
    a
}

#[derive(Debug, Clone)]
pub struct SshSettings {
    pub config_path: PathBuf,
    pub ssh_program: PathBuf,
    /// Used only for hosts whose config block has no IdentityFile.
    pub fallback_identity: Option<PathBuf>,
    pub connect_timeout: Duration,
    pub total_timeout: Duration,
}

impl SshSettings {
    pub fn new(config_path: PathBuf) -> Self {
        Self {
            config_path,
            ssh_program: platform::ssh_program(),
            fallback_identity: None,
            connect_timeout: Duration::from_secs(8),
            total_timeout: Duration::from_secs(40),
        }
    }

    /// Base ssh arguments for `host`, without the remote command.
    pub fn args(&self, host: &HostEntry, batch: bool) -> Vec<String> {
        let mut a = vec!["-F".to_string(), self.config_path.display().to_string()];
        if batch {
            a.extend([
                "-T".into(),
                "-o".into(),
                "BatchMode=yes".into(),
                "-o".into(),
                format!("ConnectTimeout={}", self.connect_timeout.as_secs()),
                // Trust-on-first-use; a changed key is still rejected.
                "-o".into(),
                "StrictHostKeyChecking=accept-new".into(),
            ]);
        }
        if host.identity_file.is_none()
            && let Some(id) = &self.fallback_identity
        {
            a.extend(["-i".into(), id.display().to_string()]);
        }
        a.push(host.alias.to_string());
        a
    }
}

/// Collect everything from one host synchronously. Blocks for up to `total_timeout`.
pub fn collect_one(settings: &SshSettings, host: &HostEntry) -> Result<HostReport, ReadError> {
    collect(settings, host, Scope::FULL).result
}

/// Collect `scope` from one host synchronously. Blocks for up to `total_timeout`.
pub fn collect(settings: &SshSettings, host: &HostEntry, scope: Scope) -> Outcome {
    if host.access == Access::Rdp {
        return Outcome {
            result: probe_rdp(host, settings.connect_timeout),
            scope: Scope::FULL,
            reach: Reach::Unchecked,
        };
    }
    let mut scope = scope;
    if scope.ping_first {
        let reach = reach(host, true, settings.connect_timeout);
        if !reach.up() {
            return Outcome {
                result: Err(ReadError::new(
                    ReadErrorKind::Unreachable,
                    skipped_text(reach, host),
                )),
                scope,
                reach,
            };
        }
        // Back after being down: anything may have changed.
        scope = Scope::FULL;
    }
    let ran = match run(settings, host, &script(scope)) {
        Ok((out, _, _)) if out.contains("===TELEPAD===") => {
            return Outcome {
                result: Ok(parse::parse_report(&out)),
                scope,
                reach: Reach::Unchecked,
            };
        }
        Ok((_, err, code)) => ssh_error(&err, code),
        Err(e) => e,
    };
    // Tell "machine is down" apart from "only SSH fails" (#125: a host that
    // drops ping but has its SSH port open is up).
    let reach = reach(host, true, settings.connect_timeout);
    Outcome {
        result: Err(ran.after(reach, host)),
        scope,
        reach,
    }
}

/// Why ssh was skipped for a host that was down.
fn skipped_text(reach: Reach, host: &HostEntry) -> String {
    match reach {
        Reach::Indirect => "down at the last attempt; behind ProxyJump / ProxyCommand, so SSH \
                            is tried again after the SSH retry time"
            .into(),
        _ => format!(
            "not reachable: no ping reply, SSH port {} closed — SSH is tried again when the \
             host answers ping or its SSH port opens (checked every round)",
            ssh_port(host)
        ),
    }
}

/// "How it runs" for one container: read-only `docker inspect` + compose files.
pub fn fetch_run_info(
    settings: &SshSettings,
    host: &HostEntry,
    c: &crate::model::Container,
) -> crate::docker_actions::RunInfo {
    use crate::docker_actions::{RunInfo, parse_run_info, run_info_script};
    let failed = |e: String| RunInfo {
        container: c.name.clone(),
        error: Some(e),
        ..Default::default()
    };
    let script = match run_info_script(c) {
        Ok(s) => s,
        Err(e) => return failed(e),
    };
    match run_script(settings, host, &script) {
        Ok((out, _, _)) if out.contains("===INSPECT===") || out.contains("ERR ") => {
            parse_run_info(&c.name, &out)
        }
        Ok((_, err, code)) => failed(explain_ssh_error(&err, code)),
        Err(e) => failed(e),
    }
}

/// Run a script with `sh -s` over BatchMode ssh; (stdout, stderr, exit code).
pub(crate) fn run_script(
    settings: &SshSettings,
    host: &HostEntry,
    script: &str,
) -> Result<(String, String, Option<i32>), String> {
    run(settings, host, script).map_err(|e| e.text)
}

/// [`run_script`] with the kind of failure.
fn run(
    settings: &SshSettings,
    host: &HostEntry,
    script: &str,
) -> Result<(String, String, Option<i32>), ReadError> {
    let mut cmd = Command::new(&settings.ssh_program);
    cmd.args(settings.args(host, true))
        .args(["sh", "-s"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    platform::hide_console(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| {
        ReadError::other(format!(
            "cannot start {}: {e}",
            settings.ssh_program.display()
        ))
    })?;

    let script = script.replace('\r', "");
    let mut stdin = child.stdin.take();
    let writer = thread::spawn(move || {
        if let Some(s) = stdin.as_mut() {
            let _ = s.write_all(script.as_bytes());
        }
        drop(stdin);
    });
    let stdout = pipe_reader(child.stdout.take(), MAX_OUTPUT);
    let stderr = pipe_reader(child.stderr.take(), MAX_OUTPUT);

    let deadline = Instant::now() + settings.total_timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            // A reader that is done early hit the limit; ssh would wait.
            Ok(None) if Instant::now() >= deadline || stdout.is_cut() || stderr.is_cut() => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Ok(None) => thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(ReadError::other(format!("ssh wait failed: {e}"))),
        }
    };
    let _ = writer.join();
    let (out, out_cut) = stdout.finish();
    let (err, err_cut) = stderr.finish();

    if out_cut || err_cut {
        return Err(ReadError::new(
            ReadErrorKind::TooMuch,
            format!(
                "the host printed more than {} MiB, reading was stopped",
                MAX_OUTPUT >> 20
            ),
        ));
    }
    let Some(status) = status else {
        return Err(ReadError::new(
            ReadErrorKind::TimedOut,
            format!("timed out after {}s", settings.total_timeout.as_secs()),
        ));
    };
    Ok((out, err, status.code()))
}

/// RDP-only Windows hosts: no metrics, just ping + "does the RDP port accept a TCP
/// connection". Up when either answers (Windows Server blocks ping by default).
pub fn probe_rdp(host: &HostEntry, timeout: Duration) -> Result<HostReport, ReadError> {
    let target = if host.hostname.is_empty() {
        host.alias.as_str()
    } else {
        host.hostname.as_str()
    };
    let ping_target = target.to_string();
    let pinger = thread::spawn(move || platform::ping(&ping_target, Duration::from_secs(2)));
    let rdp = tcp_open(target, host.port, timeout);
    let ping_ms = pinger.join().ok().flatten();
    if ping_ms.is_none() && rdp.is_err() {
        return Err(ReadError::new(
            ReadErrorKind::Unreachable,
            format!(
                "no ping reply; RDP port {}: {}",
                host.port,
                rdp.err().unwrap_or_default()
            ),
        ));
    }
    Ok(HostReport {
        hostname: target.to_string(),
        os_type: "Windows".into(),
        os_name: "Windows".into(),
        os_pretty: "Windows (Remote Desktop)".into(),
        rdp_only: true,
        ping_ms,
        rdp_open: rdp.is_ok(),
        ..Default::default()
    })
}

fn tcp_open(host: &str, port: u16, timeout: Duration) -> Result<(), String> {
    use std::net::{TcpStream, ToSocketAddrs};
    let addrs: Vec<_> = (host, port)
        .to_socket_addrs()
        .map_err(|e| format!("cannot resolve {host}: {e}"))?
        .collect();
    let mut last = format!("no address for {host}");
    for a in addrs {
        match TcpStream::connect_timeout(&a, timeout) {
            Ok(_) => return Ok(()),
            Err(e) => last = e.to_string(),
        }
    }
    Err(last)
}

/// The most a host may print in one read (#315). A whole read of a busy host
/// is well below 1 MiB, application scans a few.
pub(crate) const MAX_OUTPUT: u64 = 64 << 20;

/// Reads what a child process prints, on a thread of its own.
pub(crate) struct PipeReader {
    thread: thread::JoinHandle<String>,
    cut: Arc<AtomicBool>,
}

/// Read `r` to its end, or stop after `limit` bytes.
pub(crate) fn pipe_reader<R: Read + Send + 'static>(r: Option<R>, limit: u64) -> PipeReader {
    let cut = Arc::new(AtomicBool::new(false));
    let c = cut.clone();
    let thread = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(r) = r {
            let mut r = r.take(limit.saturating_add(1));
            let _ = r.read_to_end(&mut buf);
            if buf.len() as u64 > limit {
                c.store(true, Ordering::Relaxed);
                return String::new();
            }
        }
        String::from_utf8_lossy(&buf).into_owned()
    });
    PipeReader { thread, cut }
}

impl PipeReader {
    fn is_cut(&self) -> bool {
        self.cut.load(Ordering::Relaxed)
    }

    /// The text, and whether there was more than the limit (then it is empty).
    pub(crate) fn finish(self) -> (String, bool) {
        let text = self.thread.join().unwrap_or_default();
        (text, self.cut.load(Ordering::Relaxed))
    }
}

/// The message of [`ssh_error`], for callers that only show it.
pub fn explain_ssh_error(stderr: &str, code: Option<i32>) -> String {
    ssh_error(stderr, code).text
}

/// What ssh's own messages and its exit code say about a failed run.
pub fn ssh_error(stderr: &str, code: Option<i32>) -> ReadError {
    use ReadErrorKind as K;
    // ssh skips a private key that others can read and then fails with
    // "Permission denied", which alone looks like a wrong key.
    if let Some(key) = key_with_bad_permissions(stderr) {
        return ReadError::new(
            K::KeyRefused,
            format!(
                "private key {key} is readable by other users, so ssh ignores it — run: chmod 600 {key}"
            ),
        );
    }
    let lower = stderr.to_ascii_lowercase();
    // 126: logged in, but the shell may not run `sh`; not a refused key.
    let known = if lower.contains("permission denied") && code != Some(126) {
        Some((
            K::KeyRefused,
            "authentication failed (key not accepted, or host needs a password)",
        ))
    } else if lower.contains("host key verification failed")
        || lower.contains("remote host identification has changed")
    {
        Some((K::HostKeyChanged, "host key mismatch — check known_hosts"))
    } else if lower.contains("timed out") {
        Some((K::TimedOut, "connection timed out"))
    } else if lower.contains("connection refused") {
        Some((K::Unreachable, "connection refused"))
    } else if lower.contains("could not resolve") {
        Some((K::Unreachable, "hostname not resolvable"))
    } else if lower.contains("no route to host") || lower.contains("network is unreachable") {
        Some((K::Unreachable, "host unreachable"))
    } else if lower.contains("no matching") || lower.contains("unable to negotiate") {
        Some((K::Other, "no common SSH algorithm (legacy host)"))
    } else {
        None
    };
    if let Some((kind, text)) = known {
        return ReadError::new(kind, text);
    }
    // ssh itself fails with 255; any other code comes from the login shell.
    let kind = match code {
        Some(255) | None => K::Other,
        Some(_) => K::NoShell,
    };
    let last = stderr
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map_or_else(
            || {
                format!(
                    "ssh exited with code {}",
                    code.map_or("?".into(), |c| c.to_string())
                )
            },
            str::to_string,
        );
    ReadError::new(kind, last)
}

/// `Load key "/Users/a/.ssh/id_ed25519": bad permissions` → that path.
fn key_with_bad_permissions(stderr: &str) -> Option<&str> {
    stderr.lines().find_map(|l| {
        let rest = l.trim().strip_prefix("Load key \"")?;
        let (path, tail) = rest.split_once('"')?;
        tail.contains("bad permissions").then_some(path)
    })
}

struct Queue {
    jobs: Mutex<VecDeque<Job>>,
    ready: Condvar,
    in_flight: Mutex<HashSet<String>>,
}

/// Bounded worker pool. Jobs for a host already queued or running are ignored.
pub struct Collector {
    queue: Arc<Queue>,
}

impl Collector {
    pub fn start(
        settings: SshSettings,
        workers: usize,
        notify: Arc<dyn Fn() + Send + Sync>,
    ) -> (Self, Receiver<Update>) {
        let (tx, rx) = mpsc::channel();
        let queue = Arc::new(Queue {
            jobs: Mutex::new(VecDeque::new()),
            ready: Condvar::new(),
            in_flight: Mutex::new(HashSet::new()),
        });
        let settings = Arc::new(settings);
        for _ in 0..workers.max(1) {
            let (q, s, tx, n) = (queue.clone(), settings.clone(), tx.clone(), notify.clone());
            thread::spawn(move || worker(q, s, tx, n));
        }
        (Self { queue }, rx)
    }

    pub fn enqueue(&self, new_jobs: impl IntoIterator<Item = Job>) {
        let Ok(mut inflight) = self.queue.in_flight.lock() else {
            return;
        };
        let Ok(mut jobs) = self.queue.jobs.lock() else {
            return;
        };
        for j in new_jobs {
            if inflight.insert(j.host.alias.to_string()) {
                jobs.push_back(j);
            }
        }
        self.queue.ready.notify_all();
    }

    pub fn busy(&self) -> usize {
        self.queue.in_flight.lock().map(|s| s.len()).unwrap_or(0)
    }
}

/// A panic while reading a host is an error of that host (#315); the worker
/// goes on with the next one.
fn guarded(scope: Scope, read: impl FnOnce() -> Outcome) -> Outcome {
    caught(|| Ok::<_, String>(read())).unwrap_or_else(|e| Outcome {
        result: Err(ReadError::other(e)),
        scope,
        reach: Reach::Unchecked,
    })
}

fn worker(
    q: Arc<Queue>,
    s: Arc<SshSettings>,
    tx: Sender<Update>,
    notify: Arc<dyn Fn() + Send + Sync>,
) {
    loop {
        let job = {
            let Ok(mut jobs) = q.jobs.lock() else { return };
            loop {
                if let Some(h) = jobs.pop_front() {
                    break h;
                }
                jobs = match q.ready.wait(jobs) {
                    Ok(j) => j,
                    Err(_) => return,
                };
            }
        };
        let alias = job.host.alias.clone();
        if tx.send(Update::Started(alias.to_string())).is_err() {
            return;
        }
        notify();
        let t = Instant::now();
        let o = guarded(job.scope, || collect(&s, &job.host, job.scope));
        if let Ok(mut f) = q.in_flight.lock() {
            f.remove(alias.as_str());
        }
        if tx
            .send(Update::Done {
                alias: alias.to_string(),
                result: o.result.map(Box::new),
                scope: o.scope,
                reach: o.reach,
                elapsed: t.elapsed(),
            })
            .is_err()
        {
            return;
        }
        notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_is_an_error_of_that_host() {
        let o = guarded(Scope::LIVE, || panic!("made up"));
        let e = o.result.unwrap_err();
        assert_eq!(e.kind, ReadErrorKind::Other);
        assert!(e.text.ends_with("made up"), "{e}");
    }

    #[test]
    fn output_is_read_up_to_the_limit() {
        let read = |n: usize, limit| {
            pipe_reader(Some(std::io::Cursor::new(vec![b'x'; n])), limit).finish()
        };
        assert_eq!(read(3, 3), ("xxx".into(), false));
        assert_eq!(read(4, 3), (String::new(), true));
        assert_eq!(read(4, u64::MAX).0.len(), 4);
        // One that never ends.
        let (t, cut) = pipe_reader(Some(std::io::repeat(b'x')), 1 << 20).finish();
        assert!(t.is_empty() && cut);
    }

    /// The whole way (#315): a program that never stops printing is ended
    /// long before the time limit, and says so.
    #[test]
    fn a_host_that_never_stops_printing_is_an_error() {
        let dir = std::env::temp_dir().join(format!("telepad-flood-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let line = "x".repeat(4000);
        let (name, text) = if cfg!(windows) {
            let big = dir.join("big.txt");
            std::fs::write(&big, format!("{line}\r\n").repeat(5000)).unwrap();
            let big = big.display();
            (
                "ssh.cmd",
                format!("@echo off\r\n:a\r\ntype \"{big}\"\r\ngoto a\r\n"),
            )
        } else {
            ("ssh.sh", format!("#!/bin/sh\nexec yes {line}\n"))
        };
        let fake = dir.join(name);
        std::fs::write(&fake, text).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let mut s = SshSettings::new(dir.join("config"));
        s.ssh_program = fake;
        let e = run(&s, &HostEntry::new("web-01".parse().unwrap()), "").unwrap_err();
        assert_eq!(e.kind, ReadErrorKind::TooMuch, "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn proxied_hosts_are_not_checked_directly() {
        let mut h = HostEntry::new("db".parse().unwrap());
        h.hostname = "198.51.100.7".into();
        h.options.push(("ProxyJump".into(), "bastion".into()));
        // No ping, no connect: the answer comes before any network use.
        assert_eq!(reach(&h, true, Duration::from_millis(1)), Reach::Indirect);
        assert!(!Reach::Indirect.up());
        h.options[0] = ("proxyjump".into(), "none".into());
        assert!(!h.is_proxied());
        h.options[0] = ("ProxyCommand".into(), "ssh -W %h:%p bastion".into());
        assert!(h.is_proxied());
    }

    #[test]
    fn tcp_check_sees_an_open_and_a_closed_port() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        assert!(tcp_open("127.0.0.1", port, Duration::from_secs(2)).is_ok());
        drop(l);
        // Not the freed port: a parallel test may take it. A documentation
        // address (RFC 5737) never answers.
        assert!(tcp_open("192.0.2.1", 22, Duration::from_millis(300)).is_err());
    }

    #[test]
    fn messages_tell_ping_blocked_hosts_apart() {
        let h = HostEntry::new("web".parse().unwrap());
        assert!(Reach::Port.up() && Reach::Ping(1.0).up() && !Reach::Silent.up());
        assert_eq!(
            reach_text(Reach::Port, &h),
            " (no ping reply, SSH port 22 open)"
        );
        assert_eq!(
            reach_text(Reach::Silent, &h),
            " (no ping reply, SSH port 22 closed)"
        );
        let skipped = skipped_text(Reach::Silent, &h);
        assert!(
            skipped.contains("answers ping or its SSH port opens"),
            "{skipped}"
        );
        assert!(skipped_text(Reach::Indirect, &h).contains("SSH retry time"));
    }

    #[test]
    fn scope_switches_tiers_in_front_of_the_script() {
        let live = script(Scope::LIVE);
        assert!(live.starts_with("TP_STATIC=\nTP_SLOW=\n"), "{live}");
        assert!(script(Scope::FULL).starts_with("TP_STATIC=1\nTP_SLOW=1\n"));
        assert!(live.contains("===TELEPAD==="));
        // Parse-only check with the local sh when there is one (CI on Linux/macOS).
        // The script goes through stdin, as over ssh (Windows mangles quotes in arguments).
        let child = Command::new("sh")
            .arg("-n")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn();
        if let Ok(mut child) = child {
            if let Some(mut stdin) = child.stdin.take() {
                stdin.write_all(live.replace('\r', "").as_bytes()).unwrap();
            }
            let out = child.wait_with_output().unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
        // Tiers wrap whole sections: static before the live metrics, slow after.
        let at = |m: &str| SCRIPT.find(m).unwrap();
        assert!(at("if [ -n \"$TP_STATIC\" ]") < at("===HOSTNAME==="));
        assert!(at("===CPUINFO===") < at("===UPTIME==="));
        assert!(at("if [ -n \"$TP_SLOW\" ]") < at("===IPADDR==="));
        assert!(
            at("===IPADDR===") < at("===LISTEN===") && at("===UPDATES===") < at("===DOCKER===")
        );
    }

    /// Manual end-to-end check of the security read (#235-#240):
    /// `TELEPAD_DUMP_SCRIPT=<file>` writes the full collection script;
    /// `TELEPAD_PARSE_OUTPUT=<file>` parses a host's output and prints the
    /// findings. Run with `--ignored --nocapture`.
    #[test]
    #[ignore]
    fn security_round_trip_by_hand() {
        if let Ok(p) = std::env::var("TELEPAD_DUMP_SCRIPT") {
            std::fs::write(p, script(Scope::FULL)).unwrap();
        }
        if let Ok(p) = std::env::var("TELEPAD_PARSE_OUTPUT") {
            let r = parse::parse_report(&std::fs::read_to_string(p).unwrap());
            let (b, s) = (Default::default(), Default::default());
            let streak = Default::default();
            let f = crate::security::evaluate(&crate::security::Input {
                report: Some(&r),
                integrity: None,
                appscan: None,
                baseline: &b,
                settings: &s,
                iocs: &[],
                rules: &[],
                mail_sender: false,
                profiles_off: &[],
                mailq_history: &[],
                cpu_streak: &streak,
                now: 0,
            });
            println!(
                "live: {:?}",
                r.sec_live
                    .as_ref()
                    .map(|l| (&l.meta, l.procs.len(), l.conns.len()))
            );
            println!(
                "slow: {:?}",
                r.sec_slow.as_ref().map(|l| (
                    &l.meta.helper,
                    l.startup.len(),
                    l.keys.len(),
                    &l.noaccess
                ))
            );
            for x in f {
                println!(
                    "{:?} {} {} | {}",
                    x.severity,
                    x.check,
                    x.detail,
                    x.evidence.join(" / ")
                );
            }
        }
    }

    #[test]
    fn base64_matches_rfc4648() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn bmc_setup_args_are_shell_and_cmd_safe() {
        let s = SshSettings {
            config_path: "C:/x/telepad.ssh_config".into(),
            ssh_program: "ssh".into(),
            fallback_identity: None,
            connect_timeout: Duration::from_secs(8),
            total_timeout: Duration::from_secs(40),
        };
        let a = bmc_setup_args(&s, &HostEntry::new("docker02".parse().unwrap()));
        assert_eq!(a[0], "-t");
        let at = a.iter().position(|x| x == "docker02").unwrap();
        assert_eq!(a[at + 1], "echo");
        assert_eq!(&a[a.len() - 5..], ["|", "base64", "-d", "|", "sh"]);
        for x in &a[at + 1..] {
            assert!(
                !x.chars()
                    .any(|c| c.is_whitespace() || "\";%!^'`$&".contains(c)),
                "{x}"
            );
        }
    }

    #[test]
    fn args_are_separate_and_use_fallback_identity_only_when_missing() {
        let mut s = SshSettings::new(PathBuf::from("cfg"));
        s.fallback_identity = Some(PathBuf::from("key"));
        let mut h = HostEntry {
            alias: "nas01".parse().unwrap(),
            ..Default::default()
        };
        let a = s.args(&h, true);
        assert_eq!(a.last().unwrap(), "nas01");
        assert!(a.windows(2).any(|w| w == ["-i", "key"]));
        assert!(a.iter().any(|x| x == "BatchMode=yes"));
        assert!(!a.windows(2).any(|w| w[0] == "-o" && w[1] == "-o"));
        h.identity_file = Some("~/.ssh/id_rsa".into());
        assert!(!s.args(&h, false).iter().any(|x| x == "-i"));
    }

    #[test]
    fn explains_common_errors() {
        assert!(
            explain_ssh_error("user@x: Permission denied (publickey).", Some(255))
                .starts_with("authentication")
        );
        assert_eq!(explain_ssh_error("", Some(255)), "ssh exited with code 255");
    }

    #[test]
    fn a_failed_read_has_a_kind() {
        use ReadErrorKind as K;
        for (stderr, code, kind) in [
            (
                "ssh: connect to host 192.0.2.10 port 22: Connection timed out",
                255,
                K::TimedOut,
            ),
            (
                "ssh: connect to host 192.0.2.10 port 22: Connection refused",
                255,
                K::Unreachable,
            ),
            (
                "ssh: Could not resolve hostname web01: No such host is known.",
                255,
                K::Unreachable,
            ),
            (
                "ssh: connect to host 192.0.2.10 port 22: No route to host",
                255,
                K::Unreachable,
            ),
            (
                "ops@192.0.2.10: Permission denied (publickey).",
                255,
                K::KeyRefused,
            ),
            (
                "Load key \"/home/a/.ssh/id\": bad permissions\nops@web01: Permission denied (publickey).",
                255,
                K::KeyRefused,
            ),
            ("Host key verification failed.", 255, K::HostKeyChanged),
            (
                "Unable to negotiate with 192.0.2.10 port 22: no matching host key type found.",
                255,
                K::Other,
            ),
            ("Connection closed by 192.0.2.10 port 22", 255, K::Other),
            ("This account is currently not available.", 1, K::NoShell),
            ("sh: Permission denied", 126, K::NoShell),
            ("", 127, K::NoShell),
        ] {
            assert_eq!(ssh_error(stderr, Some(code)).kind, kind, "{stderr}");
        }
    }

    #[test]
    fn a_silent_host_is_unreachable_whatever_ssh_said() {
        let h = HostEntry::new("web01".parse().unwrap());
        let e = || ssh_error("ssh: connect: Connection timed out", Some(255));
        let silent = e().after(Reach::Silent, &h);
        assert_eq!(silent.kind, ReadErrorKind::Unreachable);
        assert_eq!(
            silent.to_string(),
            "connection timed out (no ping reply, SSH port 22 closed)"
        );
        // Up, but SSH does not answer.
        assert_eq!(
            e().after(Reach::Ping(3.0), &h).kind,
            ReadErrorKind::TimedOut
        );
    }

    #[test]
    fn explains_a_private_key_with_too_open_permissions() {
        let stderr = "@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@
            @         WARNING: UNPROTECTED PRIVATE KEY FILE!          @
            Permissions 0644 for '/Users/alice/.ssh/id_ed25519' are too open.
            This private key will be ignored.
            Load key \"/Users/alice/.ssh/id_ed25519\": bad permissions
            alice@192.0.2.10: Permission denied (publickey).";
        let msg = explain_ssh_error(stderr, Some(255));
        assert!(
            msg.contains("chmod 600 /Users/alice/.ssh/id_ed25519"),
            "{msg}"
        );
        assert!(!msg.starts_with("authentication"), "{msg}");
    }
}
