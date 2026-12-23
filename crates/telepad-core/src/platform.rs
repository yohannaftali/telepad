//! Everything OS-specific lives here.

pub use telepad_domain::rdp::RDP_CREDENTIALS;
pub use telepad_domain::shell::shell_quote;

use std::path::PathBuf;
use std::process::Command;

/// The OpenSSH client to use. `TELEPAD_SSH` overrides the default.
pub fn ssh_program() -> PathBuf {
    if let Some(p) = std::env::var_os("TELEPAD_SSH") {
        return PathBuf::from(p);
    }
    #[cfg(target_os = "windows")]
    {
        // The Windows-bundled OpenSSH understands Windows paths in `-F` and
        // `~` in IdentityFile; Git-for-Windows' ssh may not be on PATH anyway.
        if let Some(root) = std::env::var_os("SystemRoot") {
            let p = PathBuf::from(root)
                .join("System32")
                .join("OpenSSH")
                .join("ssh.exe");
            if p.exists() {
                return p;
            }
        }
    }
    PathBuf::from("ssh")
}

/// Open an https:// link in the default browser (release notes).
/// A system notification (#256: a long copy ended while Telepad was
/// behind other windows). Best effort: an error is only reported.
pub fn notify(title: &str, body: &str) -> Result<(), String> {
    notify_rust::Notification::new()
        .summary(title)
        .body(body)
        .appname("Telepad")
        .show()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub fn open_url(url: &str) -> Result<(), String> {
    if !url.starts_with("https://") || url.chars().any(|c| c.is_control() || c == '"' || c == ' ') {
        return Err(format!("not an https link: {url}"));
    }
    open_url_impl(url).map_err(|e| format!("cannot open the browser: {e}"))
}

#[cfg(target_os = "windows")]
fn open_url_impl(url: &str) -> std::io::Result<()> {
    // No shell involved: the URL is one argument to the protocol handler.
    Command::new("rundll32.exe")
        .args(["url.dll,FileProtocolHandler", url])
        .spawn()
        .map(|_| ())
}

#[cfg(target_os = "macos")]
fn open_url_impl(url: &str) -> std::io::Result<()> {
    Command::new("open").arg(url).spawn().map(|_| ())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn open_url_impl(url: &str) -> std::io::Result<()> {
    Command::new("xdg-open").arg(url).spawn().map(|_| ())
}

/// `ssh-keygen` next to the OpenSSH client Telepad uses (#101).
pub fn ssh_keygen_program() -> PathBuf {
    let ssh = ssh_program();
    let name = if cfg!(target_os = "windows") {
        "ssh-keygen.exe"
    } else {
        "ssh-keygen"
    };
    match ssh.parent() {
        Some(dir) if !dir.as_os_str().is_empty() && dir.join(name).exists() => dir.join(name),
        _ => PathBuf::from(name),
    }
}

/// A private key others can read (#101). macOS / Linux: group / other mode
/// bits; Windows: not checked here (ssh-keygen and the user profile set the
/// ACL).
pub fn private_key_permission_warning(
    _path: &std::path::Path,
    meta: &std::fs::Metadata,
) -> Option<String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = meta.permissions().mode() & 0o777;
        if mode & 0o077 != 0 {
            return Some(format!(
                "mode {mode:o}: others can read it (ssh refuses such keys); chmod 600"
            ));
        }
    }
    #[cfg(not(unix))]
    let _ = meta;
    None
}

/// What to install when `ssh-keygen` is missing (#101).
pub fn ssh_keygen_missing() -> String {
    if cfg!(target_os = "windows") {
        "ssh-keygen not found: add the Windows feature \"OpenSSH Client\" (Settings > System > Optional features)".into()
    } else if cfg!(target_os = "macos") {
        "ssh-keygen not found (it comes with macOS; check PATH or TELEPAD_SSH)".into()
    } else {
        "ssh-keygen not found: install the openssh-client package".into()
    }
}

/// `user@computer`, the default comment of a new key.
pub fn user_at_host() -> String {
    let user = std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_else(|_| "me".into());
    let host = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .or_else(|| {
            std::fs::read_to_string("/etc/hostname")
                .ok()
                .map(|s| s.trim().to_string())
        })
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| "computer".into());
    format!("{user}@{host}")
}

/// Telepad's database files readable by their owner only (#110): the file
/// and its `-wal` / `-shm` / `-journal` companions, `0600` on macOS / Linux
/// (SQLite creates the companions with the database's mode). Windows: the
/// folder's ACL applies (the per-user data folder is private).
pub fn restrict_db_files(path: &std::path::Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if path.as_os_str() == ":memory:" {
            return Ok(());
        }
        let mut first_error = None;
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let mut p = path.as_os_str().to_os_string();
            p.push(suffix);
            let p = std::path::PathBuf::from(p);
            if !p.exists() {
                continue;
            }
            let mode = std::fs::metadata(&p).map(|m| m.permissions().mode() & 0o777);
            if mode.as_ref().is_ok_and(|m| *m == 0o600) {
                continue;
            }
            if let Err(e) = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600))
                && first_error.is_none()
            {
                first_error = Some(format!("{} stays readable by others ({e})", p.display()));
            }
        }
        match first_error {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

/// A folder for keys: owner only (`0700` on macOS / Linux; Windows: the
/// profile's own ACL, inherited).
pub fn restrict_dir_to_owner(dir: &std::path::Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("cannot set the permissions of {}: {e}", dir.display()))
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
        Ok(())
    }
}

/// Make a file readable by its owner only (#101: written private keys).
/// macOS / Linux: mode 600. Windows: no inherited entries, full control for
/// the current user only (`icacls`, arguments passed separately).
pub fn restrict_to_owner(path: &std::path::Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| format!("cannot set the permissions of {}: {e}", path.display()))
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        // By SID (#112): `%USERNAME%` does not resolve for every domain or
        // Microsoft account, the SID of the logged-in user always does.
        let who = current_user_sid().map_or_else(
            || std::env::var("USERNAME").unwrap_or_default(),
            |sid| format!("*{sid}"),
        );
        if who.is_empty() {
            return Err("cannot tell who the current user is".into());
        }
        let out = Command::new(system32("icacls.exe"))
            .arg(path)
            .args(["/inheritance:r", "/grant:r"])
            .arg(format!("{who}:F"))
            .creation_flags(0x0800_0000)
            .output()
            .map_err(|e| format!("icacls: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            Err(format!(
                "cannot restrict {} to your user: {}",
                path.display(),
                String::from_utf8_lossy(&out.stderr).trim()
            ))
        }
    }
    #[cfg(not(any(unix, target_os = "windows")))]
    {
        let _ = path;
        Ok(())
    }
}

/// `%SystemRoot%\System32\<exe>`, so a same-named program elsewhere on
/// PATH (Git for Windows' `whoami`, …) is never run instead.
#[cfg(target_os = "windows")]
fn system32(exe: &str) -> PathBuf {
    std::env::var_os("SystemRoot")
        .map(|r| PathBuf::from(r).join("System32").join(exe))
        .filter(|p| p.exists())
        .unwrap_or_else(|| PathBuf::from(exe))
}

/// SID of the user Telepad runs as (`S-1-5-21-…`), from `whoami /user`.
#[cfg(target_os = "windows")]
pub fn current_user_sid() -> Option<String> {
    use std::os::windows::process::CommandExt;
    let out = Command::new(system32("whoami.exe"))
        .args(["/user", "/fo", "csv", "/nh"])
        .creation_flags(0x0800_0000)
        .output()
        .ok()?;
    parse_whoami_sid(&String::from_utf8_lossy(&out.stdout))
}

/// The SID column of `whoami /user /fo csv /nh` (`"pc\user","S-1-5-…"`).
pub fn parse_whoami_sid(out: &str) -> Option<String> {
    let sid = out.trim().rsplit(',').next()?.trim().trim_matches('"');
    (sid.starts_with("S-1-")
        && sid
            .chars()
            .all(|c| c.is_ascii_digit() || c == '-' || c == 'S'))
    .then(|| sid.to_string())
}

/// Show a local folder in the system's file manager (#100: a history
/// line's folder). Only an existing folder; no shell involved.
pub fn open_folder(path: &std::path::Path) -> Result<(), String> {
    let dir = if path.is_dir() {
        path.to_path_buf()
    } else {
        path.parent()
            .filter(|p| p.is_dir())
            .map(std::path::Path::to_path_buf)
            .ok_or_else(|| format!("{} does not exist any more", path.display()))?
    };
    open_folder_impl(&dir).map_err(|e| format!("cannot open {}: {e}", dir.display()))
}

#[cfg(target_os = "windows")]
fn open_folder_impl(dir: &std::path::Path) -> std::io::Result<()> {
    Command::new("explorer.exe").arg(dir).spawn().map(|_| ())
}

#[cfg(target_os = "macos")]
fn open_folder_impl(dir: &std::path::Path) -> std::io::Result<()> {
    Command::new("open").arg(dir).spawn().map(|_| ())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn open_folder_impl(dir: &std::path::Path) -> std::io::Result<()> {
    Command::new("xdg-open").arg(dir).spawn().map(|_| ())
}

/// Files that run code when opened: Telepad never opens them (#252).
const RUNS: &[&str] = &[
    "exe", "com", "bat", "cmd", "ps1", "psm1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "msi",
    "msp", "scr", "lnk", "url", "hta", "cpl", "jar", "reg", "sh", "bash", "zsh", "command", "app",
    "py", "pl", "rb", "appimage", "desktop", "run", "bin",
];

/// Why a local file is not opened with its app, if it is not.
pub fn open_refused(path: &std::path::Path) -> Option<&'static str> {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if RUNS.contains(&ext.as_str()) {
        return Some("Telepad does not open programs or scripts");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o111 != 0) {
            return Some("Telepad does not open programs or scripts");
        }
    }
    None
}

/// Open a local file with its default app (#252); never a program or script.
pub fn open_file(path: &std::path::Path) -> Result<(), String> {
    if let Some(why) = open_refused(path) {
        return Err(why.into());
    }
    if !path.is_file() {
        return Err(format!("{} is not a file", path.display()));
    }
    #[cfg(target_os = "windows")]
    let r = Command::new("explorer.exe").arg(path).spawn();
    #[cfg(target_os = "macos")]
    let r = Command::new("open").arg(path).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let r = Command::new("xdg-open").arg(path).spawn();
    r.map(|_| ())
        .map_err(|e| format!("cannot open {}: {e}", path.display()))
}

/// Show a local file or folder selected in the system's file manager (#252).
pub fn reveal(path: &std::path::Path) -> Result<(), String> {
    if std::fs::symlink_metadata(path).is_err() {
        return Err(format!("{} does not exist any more", path.display()));
    }
    #[cfg(target_os = "windows")]
    let r = {
        // One argument: explorer takes `/select,` and the path together.
        let mut a = std::ffi::OsString::from("/select,");
        a.push(path.as_os_str());
        Command::new("explorer.exe").arg(a).spawn()
    };
    #[cfg(target_os = "macos")]
    let r = Command::new("open").arg("-R").arg(path).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    return open_folder(path);
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    r.map(|_| ())
        .map_err(|e| format!("cannot show {}: {e}", path.display()))
}

/// Per-user data folder for an installed Telepad: `%APPDATA%\Telepad` on Windows,
/// `~/Library/Application Support/Telepad` on macOS, `$XDG_DATA_HOME/telepad`
/// (or `~/.local/share/telepad`) elsewhere.
pub fn user_data_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("Telepad"))
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME").map(|h| {
            PathBuf::from(h)
                .join("Library")
                .join("Application Support")
                .join("Telepad")
        })
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::env::var_os("XDG_DATA_HOME")
            .filter(|d| !d.is_empty())
            .map(|d| PathBuf::from(d).join("telepad"))
            .or_else(|| {
                std::env::var_os("HOME").map(|h| {
                    PathBuf::from(h)
                        .join(".local")
                        .join("share")
                        .join("telepad")
                })
            })
    }
}

/// The `.app` bundle an executable lives in (`…/Telepad.app/Contents/MacOS/telepad`).
pub fn app_bundle_of(exe: &std::path::Path) -> Option<PathBuf> {
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let bundle = contents.parent()?;
    let is_bundle = macos.file_name()? == "MacOS"
        && contents.file_name()? == "Contents"
        && bundle
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("app"));
    is_bundle.then(|| bundle.to_path_buf())
}

/// After the updater swapped the executable: inside a macOS `.app`, re-apply the
/// ad-hoc signature, because replacing a file breaks the bundle's seal and
/// macOS may then refuse to start it. Elsewhere nothing to do.
pub fn after_self_update(exe: &std::path::Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    if let Some(bundle) = app_bundle_of(exe) {
        let out = Command::new("/usr/bin/codesign")
            .args(["--force", "--deep", "--sign", "-"])
            .arg(&bundle)
            .output()
            .map_err(|e| format!("cannot run codesign: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "updated, but re-signing {} failed: {}",
                bundle.display(),
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = exe;
    Ok(())
}

/// Add execute permission (rwxr-xr-x) on Unix; nothing to do on Windows.
pub fn make_executable(path: &std::path::Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perm = std::fs::metadata(path)?.permissions();
        perm.set_mode(perm.mode() | 0o755);
        std::fs::set_permissions(path, perm)?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Stop background ssh processes from flashing a console window on Windows.
pub fn hide_console(cmd: &mut Command) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(target_os = "windows"))]
    let _ = cmd;
}

/// Stop a child process and what it started, and wait for its end.
#[cfg(target_os = "windows")]
pub fn stop_process(child: &mut std::process::Child) {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    let own = Pid::from_u32(child.id());
    let Ok(mut sys) = System::new() else {
        let _ = child.kill();
        let _ = child.wait();
        return;
    };
    let what = ProcessRefreshKind::nothing();
    sys.refresh_processes_specifics(ProcessesToUpdate::Some(&[own]), true, what);
    let mut tree = vec![(own, sys.process(own).map_or(u64::MAX, |p| p.start_time()))];
    let _ = child.kill();
    let _ = child.wait();
    // Its children still name it as their parent, and its id is not given out
    // again while `child` is open. (`taskkill /T` takes seconds on a busy PC.)
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, what);
    let mut i = 0;
    while let Some(&(parent, since)) = tree.get(i) {
        for (pid, p) in sys.processes() {
            // An id is used again: a real child is not older than its parent.
            let known = tree.iter().any(|(t, _)| t == pid);
            if p.parent() == Some(parent) && p.start_time() >= since && !known {
                tree.push((*pid, p.start_time()));
                p.kill();
            }
        }
        i += 1;
    }
}

/// Stop a child process and what it started, and wait for its end: asked
/// first (SIGTERM: rsync ends its helpers and removes its temporary files),
/// then killed.
#[cfg(not(target_os = "windows"))]
pub fn stop_process(child: &mut std::process::Child) {
    let asked = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    for _ in 0..if asked { 25 } else { 0 } {
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let _ = child.kill();
    let _ = child.wait();
}

pub fn command_line(program: &std::path::Path, args: &[String]) -> String {
    std::iter::once(program.display().to_string())
        .chain(args.iter().cloned())
        .map(|a| shell_quote(&a))
        .collect::<Vec<_>>()
        .join(" ")
}

/// One ICMP echo via the system `ping` (no admin rights needed). Returns the
/// round-trip time in ms when a reply came back. `host` is validated so it can
/// never be read as a ping option.
pub fn ping(host: &str, timeout: std::time::Duration) -> Option<f32> {
    if host.is_empty()
        || host.starts_with('-')
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-_:".contains(c))
    {
        return None;
    }
    let ms = timeout.as_millis().max(500);
    let mut cmd = Command::new("ping");
    #[cfg(target_os = "windows")]
    cmd.args(["-n", "1", "-w", &ms.to_string(), host]);
    #[cfg(target_os = "macos")]
    cmd.args(["-c", "1", "-W", &ms.to_string(), host]);
    #[cfg(all(unix, not(target_os = "macos")))]
    cmd.args(["-c", "1", "-W", &ms.div_ceil(1000).to_string(), host]);
    hide_console(&mut cmd);
    let out = cmd.stdin(std::process::Stdio::null()).output().ok()?;
    parse_ping(&String::from_utf8_lossy(&out.stdout))
}

/// A reply line contains `TTL=`/`ttl=` in every locale; Windows `ping` exits 0
/// even for "Destination host unreachable", so the exit code is not used.
pub fn parse_ping(out: &str) -> Option<f32> {
    let line = out
        .lines()
        .find(|l| l.to_ascii_lowercase().contains("ttl="))?;
    let lower = line.to_ascii_lowercase();
    if let Some(i) = lower.find("time<") {
        let _ = i;
        return Some(0.5);
    }
    // Localised output (e.g. "waktu=3ms") still has the TTL line: a reply, time unknown.
    let Some(t) = lower.split("time=").nth(1) else {
        return Some(0.0);
    };
    let num: String = t
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    Some(num.parse().unwrap_or(0.0))
}

/// Open a Remote Desktop session to `host:port`.
pub fn open_rdp(host: &str, port: u16) -> Result<(), String> {
    if host.is_empty()
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-_:[]".contains(c))
    {
        return Err(format!("invalid RDP host '{host}'"));
    }
    let target = if port == 3389 {
        host.to_string()
    } else {
        format!("{host}:{port}")
    };
    open_rdp_impl(&target).map_err(|e| format!("cannot start Remote Desktop: {e}"))
}

#[cfg(target_os = "windows")]
fn open_rdp_impl(target: &str) -> std::io::Result<()> {
    // mstsc is a GUI app; the target is one validated argument, no shell involved.
    Command::new("mstsc.exe")
        .arg(format!("/v:{target}"))
        .spawn()
        .map(|_| ())
}

#[cfg(target_os = "macos")]
fn open_rdp_impl(target: &str) -> std::io::Result<()> {
    // Microsoft Remote Desktop / Windows App handles rdp:// URLs.
    Command::new("open")
        .arg(format!("rdp://full%20address=s:{target}"))
        .spawn()
        .map(|_| ())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn open_rdp_impl(target: &str) -> std::io::Result<()> {
    let mut last = std::io::Error::new(std::io::ErrorKind::NotFound, "no RDP client found");
    for (prog, arg) in [
        ("xfreerdp3", format!("/v:{target}")),
        ("xfreerdp", format!("/v:{target}")),
        ("remmina", format!("rdp://{target}")),
    ] {
        match Command::new(prog).arg(&arg).spawn() {
            Ok(_) => return Ok(()),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// Open Remote Desktop with saved settings (#102): Windows / macOS get a
/// temporary `.rdp` file (owner-only, removed after the client read it);
/// Linux gets `xfreerdp` arguments (Remmina the file). Returns what the
/// client could not take, for a note.
pub fn open_rdp_with(
    settings: &crate::rdp::RdpSettings,
    host: &str,
    port: u16,
    alias: &str,
) -> Result<Vec<&'static str>, String> {
    settings.validate()?;
    let target_host = if settings.address.is_empty() {
        host
    } else {
        settings.address.as_str()
    };
    if !target_host
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || ".-_:[]".contains(c))
        || target_host.is_empty()
    {
        return Err(format!("invalid RDP host '{target_host}'"));
    }
    let safe: String = alias
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let write_file = || -> Result<PathBuf, String> {
        let dir = std::env::temp_dir().join("telepad-rdp");
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        restrict_dir_to_owner(&dir)?;
        let file = dir.join(format!("{safe}-{}.rdp", std::process::id()));
        std::fs::write(&file, crate::rdp::encode_file(&settings.render(host, port)))
            .map_err(|e| format!("cannot write {}: {e}", file.display()))?;
        restrict_to_owner(&file)?;
        Ok(file)
    };
    // The client reads the file when it starts; remove it a little later.
    let remove_later = |file: PathBuf| {
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(30));
            let _ = std::fs::remove_file(file);
        });
    };
    #[cfg(target_os = "windows")]
    {
        let file = write_file()?;
        Command::new("mstsc.exe")
            .arg(&file)
            .spawn()
            .map_err(|e| format!("cannot start Remote Desktop: {e}"))?;
        remove_later(file);
        Ok(Vec::new())
    }
    #[cfg(target_os = "macos")]
    {
        let file = write_file()?;
        Command::new("open")
            .arg(&file)
            .spawn()
            .map_err(|e| format!("cannot open Windows App / Microsoft Remote Desktop: {e}"))?;
        remove_later(file);
        Ok(Vec::new())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let (args, not) = settings.xfreerdp_args(host, port);
        for prog in ["xfreerdp3", "xfreerdp"] {
            if Command::new(prog).args(&args).spawn().is_ok() {
                return Ok(not);
            }
        }
        let file = write_file()?;
        Command::new("remmina")
            .arg(&file)
            .spawn()
            .map_err(|e| format!("no RDP client found (xfreerdp, Remmina): {e}"))?;
        remove_later(file);
        Ok(Vec::new())
    }
}

/// `TERMSRV/<host>` for an address (`host`, `host:port`, `[v6]:port`).
pub fn rdp_credential_target(address: &str) -> String {
    let a = address.trim();
    let host = match a.rsplit_once(':') {
        Some((h, p)) if p.parse::<u16>().is_ok() && (!h.contains(':') || h.ends_with(']')) => h,
        _ => a,
    };
    format!("TERMSRV/{host}")
}

#[cfg(target_os = "windows")]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Is a Remote Desktop password saved for this address?
pub fn rdp_credential_saved(address: &str) -> bool {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::Security::Credentials::{
            CRED_TYPE_DOMAIN_PASSWORD, CREDENTIALW, CredFree, CredReadW,
        };
        let target = wide(&rdp_credential_target(address));
        let mut cred: *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: `target` is NUL-terminated; on success the buffer Windows
        // allocated is freed at once, nothing in it is read.
        unsafe {
            if CredReadW(target.as_ptr(), CRED_TYPE_DOMAIN_PASSWORD, 0, &mut cred) != 0 {
                CredFree(cred.cast());
                return true;
            }
        }
        false
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = address;
        false
    }
}

/// Save the Remote Desktop password for `address` (user `DOMAIN\user` or
/// `user`). Replaces an existing one for the same address.
pub fn save_rdp_credential(address: &str, user: &str, password: &str) -> Result<(), String> {
    if user.trim().is_empty() || password.is_empty() {
        return Err("User and password are needed".into());
    }
    if user.chars().any(char::is_control) {
        return Err("The user must be one line".into());
    }
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::Security::Credentials::{
            CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_DOMAIN_PASSWORD, CREDENTIALW, CredWriteW,
        };
        let mut target = wide(&rdp_credential_target(address));
        let mut user_w = wide(user.trim());
        // The blob is the password in UTF-16, without the trailing NUL.
        let mut blob: Vec<u8> = password.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let cred = CREDENTIALW {
            Type: CRED_TYPE_DOMAIN_PASSWORD,
            TargetName: target.as_mut_ptr(),
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            UserName: user_w.as_mut_ptr(),
            ..Default::default()
        };
        // SAFETY: every pointer in `cred` points into a live, NUL-terminated
        // (strings) or exactly sized (blob) buffer for the whole call.
        let ok = unsafe { CredWriteW(&cred, 0) } != 0;
        blob.iter_mut().for_each(|b| *b = 0);
        if ok {
            Ok(())
        } else {
            Err(format!(
                "Windows did not save it: {}",
                std::io::Error::last_os_error()
            ))
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = address;
        Err("Saving the Remote Desktop password is for Windows only".into())
    }
}

/// Delete the saved Remote Desktop password for `address` (none saved: Ok).
pub fn forget_rdp_credential(address: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::Security::Credentials::{CRED_TYPE_DOMAIN_PASSWORD, CredDeleteW};
        if !rdp_credential_saved(address) {
            return Ok(());
        }
        let target = wide(&rdp_credential_target(address));
        // SAFETY: `target` is NUL-terminated and lives for the call.
        let ok = unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_DOMAIN_PASSWORD, 0) } != 0;
        if ok {
            Ok(())
        } else {
            Err(format!(
                "Windows did not delete it: {}",
                std::io::Error::last_os_error()
            ))
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = address;
        Ok(())
    }
}

/// Open an interactive ssh session in a new terminal window.
pub fn open_terminal(program: &std::path::Path, args: &[String]) -> Result<(), String> {
    open_terminal_impl(program, args).map_err(|e| format!("cannot open terminal: {e}"))
}

/// An interactive shell of this computer in a new terminal window, started
/// in the home folder (#129): Windows Terminal (else PowerShell in its own
/// console), Terminal.app, or the first terminal emulator found on Linux.
pub fn open_local_shell() -> std::io::Result<()> {
    let home = crate::files::local_home();
    open_local_shell_impl(std::path::Path::new(&home))
}

#[cfg(target_os = "windows")]
fn open_local_shell_impl(home: &std::path::Path) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
    let wt = std::env::var_os("LOCALAPPDATA")
        .map(|d| std::path::PathBuf::from(d).join(r"Microsoft\WindowsApps\wt.exe"))
        .filter(|p| p.exists());
    if let Some(wt) = wt {
        return Command::new(wt)
            .args(["-w", "telepad", "new-tab", "--title", "This computer", "-d"])
            .arg(home)
            .spawn()
            .map(|_| ());
    }
    let ps = std::env::var_os("SystemRoot")
        .map(|r| {
            std::path::PathBuf::from(r).join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
        })
        .filter(|p| p.exists())
        .unwrap_or_else(|| "powershell.exe".into());
    Command::new(ps)
        .arg("-NoLogo")
        .current_dir(home)
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .map(|_| ())
}

#[cfg(target_os = "macos")]
fn open_local_shell_impl(home: &std::path::Path) -> std::io::Result<()> {
    Command::new("open")
        .args(["-a", "Terminal"])
        .arg(home)
        .spawn()
        .map(|_| ())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn open_local_shell_impl(home: &std::path::Path) -> std::io::Result<()> {
    let mut last = std::io::Error::new(std::io::ErrorKind::NotFound, "no terminal emulator found");
    for term in [
        "x-terminal-emulator",
        "gnome-terminal",
        "konsole",
        "xfce4-terminal",
        "alacritty",
        "kitty",
        "xterm",
    ] {
        match Command::new(term).current_dir(home).spawn() {
            Ok(_) => return Ok(()),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// Windows: Rust always passes the parent's std handles to the child, and a
/// GUI parent has none, so spawning ssh.exe directly (even with
/// CREATE_NEW_CONSOLE) leaves it with no terminal. Instead, hand the command
/// to Windows Terminal, or to `cmd /c start`, which give it a real console.
#[cfg(target_os = "windows")]
fn open_terminal_impl(program: &std::path::Path, args: &[String]) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let bad = |chars: &str| {
        std::iter::once(program.display().to_string())
            .chain(args.iter().cloned())
            .any(|a| a.chars().any(|c| chars.contains(c) || c.is_control()))
    };

    let wt = std::env::var_os("LOCALAPPDATA")
        .map(|d| std::path::PathBuf::from(d).join(r"Microsoft\WindowsApps\wt.exe"))
        .filter(|p| p.exists());
    // `;` separates commands in wt's command line.
    if let Some(wt) = wt.filter(|_| !bad(";\"")) {
        let title = args.last().cloned().unwrap_or_else(|| "ssh".into());
        // One named window; each host opens as a new tab in it.
        return Command::new(wt)
            .args(["-w", "telepad", "new-tab", "--title", &title])
            .arg(program)
            .args(args)
            .spawn()
            .map(|_| ());
    }

    // Every argument is double-quoted, so only these could escape cmd's parsing.
    if bad("\"%!^") {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "config path or host alias contains characters that cannot be passed safely to cmd.exe",
        ));
    }
    let quoted: Vec<String> = std::iter::once(program.display().to_string())
        .chain(args.iter().cloned())
        .map(|a| format!("\"{a}\""))
        .collect();
    let title = args.last().cloned().unwrap_or_else(|| "ssh".into());
    let line = format!("/d /c start \"{title}\" {}", quoted.join(" "));
    // cmd.exe stops at 8 191 characters (#236: the helper setup is longer).
    if line.len() > 8000 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "this command is too long for cmd.exe: install Windows Terminal (wt.exe) and try again",
        ));
    }
    Command::new("cmd.exe")
        .raw_arg(line)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
}

#[cfg(target_os = "macos")]
fn open_terminal_impl(program: &std::path::Path, args: &[String]) -> std::io::Result<()> {
    let line = command_line(program, args);
    let escaped = line.replace('\\', "\\\\").replace('"', "\\\"");
    Command::new("osascript")
        .args([
            "-e",
            &format!("tell application \"Terminal\" to do script \"{escaped}\""),
            "-e",
            "tell application \"Terminal\" to activate",
        ])
        .spawn()
        .map(|_| ())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn open_terminal_impl(program: &std::path::Path, args: &[String]) -> std::io::Result<()> {
    let candidates: &[(&str, &[&str])] = &[
        ("x-terminal-emulator", &["-e"]),
        ("gnome-terminal", &["--"]),
        ("konsole", &["-e"]),
        ("xfce4-terminal", &["-x"]),
        ("alacritty", &["-e"]),
        ("kitty", &[]),
        ("xterm", &["-e"]),
    ];
    let mut last = std::io::Error::new(std::io::ErrorKind::NotFound, "no terminal emulator found");
    for (term, pre) in candidates {
        match Command::new(term)
            .args(*pre)
            .arg(program)
            .args(args)
            .spawn()
        {
            Ok(_) => return Ok(()),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// Set for the program that `opengl_without_a_graphics_driver` starts.
const NO_DRIVER: &str = "/nonexistent";

/// The window is drawn by the processor: moving parts should be few.
pub fn draws_in_software() -> bool {
    cfg!(target_os = "linux") && std::env::var_os("VK_DRIVER_FILES").is_some_and(|v| v == NO_DRIVER)
}

/// GPUI opens no Wayland window without Vulkan, and some versions of Mesa's
/// software Vulkan draw a black one (Ubuntu 22.04). The same systems, mostly
/// virtual machines, draw well through X11 (XWayland) with OpenGL, also in
/// software: start this program again that way. Call it first in `main`;
/// `better` (no hardware Vulkan, but OpenGL?) is only asked on Linux.
pub fn opengl_without_a_graphics_driver(better: impl FnOnce() -> bool) {
    #[cfg(not(target_os = "linux"))]
    let _ = better;
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        const DRIVERS: [&str; 2] = ["VK_DRIVER_FILES", "VK_ICD_FILENAMES"];
        let set = |k: &str| std::env::var_os(k).is_some_and(|v| !v.is_empty());
        // Drivers named by hand are what the user wants; the program started
        // again below has them named too, so it goes on.
        if DRIVERS.into_iter().any(set) || !set("DISPLAY") || !better() {
            return;
        }
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let mut again = std::process::Command::new(exe);
        again
            .args(std::env::args_os().skip(1))
            .env_remove("WAYLAND_DISPLAY");
        for k in DRIVERS {
            again.env(k, NO_DRIVER);
        }
        // Returns only when it could not start: go on as we are.
        eprintln!("could not restart with OpenGL: {}", again.exec());
    }
}

/// Which storage property [`storage_property`] asks for (#196).
#[cfg(target_os = "windows")]
#[derive(Debug, Clone, Copy)]
pub enum StorageProperty {
    /// `STORAGE_DEVICE_DESCRIPTOR`: vendor / product / bus.
    Device,
    /// `STORAGE_TEMPERATURE_DATA_DESCRIPTOR`: the drive's temperature sensors.
    Temperature,
}

/// The raw answer of `IOCTL_STORAGE_QUERY_PROPERTY` for `\.\PhysicalDrive<n>`
/// (#196), `None` when the drive does not exist or does not answer. The
/// drive is opened with no read or write access (property queries need
/// none, so no administrator rights); nothing is read from or written to it.
#[cfg(target_os = "windows")]
pub fn storage_property(drive: u32, property: StorageProperty) -> Option<Vec<u8>> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::{
        IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery, STORAGE_PROPERTY_QUERY,
        StorageDeviceProperty, StorageDeviceTemperatureProperty,
    };

    let path = wide(&format!(r"\\.\PhysicalDrive{drive}"));
    // SAFETY: `path` is NUL-terminated; access 0 asks for no read / write
    // rights; the handle is checked and closed below on every path.
    let handle = unsafe {
        CreateFileW(
            path.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE || handle.is_null() {
        return None;
    }
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: match property {
            StorageProperty::Device => StorageDeviceProperty,
            StorageProperty::Temperature => StorageDeviceTemperatureProperty,
        },
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };
    let mut buf = vec![0u8; 4096];
    let mut got = 0u32;
    // SAFETY: `query` and `buf` outlive the call and their sizes are passed
    // exactly; the call is synchronous (no OVERLAPPED).
    let ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            std::ptr::from_ref(&query).cast(),
            u32::try_from(std::mem::size_of::<STORAGE_PROPERTY_QUERY>()).unwrap_or(0),
            buf.as_mut_ptr().cast(),
            u32::try_from(buf.len()).unwrap_or(0),
            &mut got,
            std::ptr::null_mut(),
        )
    } != 0;
    // SAFETY: `handle` is the valid handle opened above, closed once.
    unsafe {
        CloseHandle(handle);
    }
    if !ok {
        return None;
    }
    buf.truncate(usize::try_from(got).unwrap_or(0));
    Some(buf)
}

#[cfg(test)]
mod open_tests {

    #[test]
    fn programs_and_scripts_are_never_opened() {
        for p in ["a.EXE", "run.ps1", "x.sh", "Setup.msi", "y.lnk"] {
            assert!(
                super::open_refused(std::path::Path::new(p)).is_some(),
                "{p}"
            );
        }
        assert!(super::open_refused(std::path::Path::new("photo.png")).is_none());
        assert!(super::open_file(std::path::Path::new("missing-file.txt")).is_err());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ping_replies_and_ignores_unreachable() {
        assert_eq!(
            parse_ping("Reply from 198.51.100.5: bytes=32 time<1ms TTL=127"),
            Some(0.5)
        );
        assert_eq!(
            parse_ping("Reply from 10.0.0.1: bytes=32 time=12ms TTL=64"),
            Some(12.0)
        );
        assert_eq!(
            parse_ping("64 bytes from 10.0.0.1: icmp_seq=1 ttl=64 time=0.531 ms"),
            Some(0.531)
        );
        assert_eq!(
            parse_ping("Balasan dari 10.0.0.1: byte=32 waktu=3ms TTL=64"),
            Some(0.0)
        );
        assert_eq!(
            parse_ping("Reply from 198.51.100.1: Destination host unreachable."),
            None
        );
        assert_eq!(parse_ping("Request timed out."), None);
        assert_eq!(ping("-n", std::time::Duration::from_secs(1)), None);
    }

    #[test]
    fn finds_the_app_bundle_of_an_executable() {
        let b = app_bundle_of(std::path::Path::new(
            "/Applications/Telepad.app/Contents/MacOS/telepad",
        ));
        assert_eq!(b, Some(PathBuf::from("/Applications/Telepad.app")));
        assert_eq!(
            app_bundle_of(std::path::Path::new("/opt/telepad/telepad")),
            None
        );
        assert_eq!(
            app_bundle_of(std::path::Path::new("/x/Contents/MacOS/telepad")),
            None
        );
    }

    #[cfg(unix)]
    #[test]
    fn make_executable_sets_execute_bits() {
        use std::os::unix::fs::PermissionsExt;
        let p = std::env::temp_dir().join(format!("telepad-x-{}", std::process::id()));
        std::fs::write(
            &p,
            b"#!/bin/sh
",
        )
        .unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
        make_executable(&p).unwrap();
        let mode = std::fs::metadata(&p).unwrap().permissions().mode() & 0o777;
        std::fs::remove_file(&p).ok();
        assert_eq!(mode, 0o755);
    }

    #[test]
    fn rdp_credential_targets_drop_the_port() {
        assert_eq!(
            super::rdp_credential_target("198.51.100.20"),
            "TERMSRV/198.51.100.20"
        );
        assert_eq!(
            super::rdp_credential_target("win1.example:3390"),
            "TERMSRV/win1.example"
        );
        assert_eq!(
            super::rdp_credential_target("[2001:db8::5]:3389"),
            "TERMSRV/[2001:db8::5]"
        );
        assert_eq!(
            super::rdp_credential_target("2001:db8::5"),
            "TERMSRV/2001:db8::5"
        );
    }

    /// Writes, checks and deletes a real credential for a documentation
    /// address: run with `TELEPAD_TEST_CREDMAN=1` (Windows).
    #[test]
    fn rdp_credential_round_trip() {
        if std::env::var_os("TELEPAD_TEST_CREDMAN").is_none() || !super::RDP_CREDENTIALS {
            return;
        }
        let a = "192.0.2.199";
        let _ = super::forget_rdp_credential(a);
        assert!(!super::rdp_credential_saved(a));
        super::save_rdp_credential(a, "LAB\\ops", "not-a-real-password").unwrap();
        assert!(super::rdp_credential_saved(a));
        super::forget_rdp_credential(a).unwrap();
        assert!(!super::rdp_credential_saved(a));
    }
}

/// Starts a program with its own windows, as a double-click would, and waits
/// for its end (#332): the exit code if Windows gives one. Windows itself asks
/// for administrator rights when the program wants them, or always (`admin`). A name without a
/// folder is a program of Windows itself.
#[cfg(target_os = "windows")]
pub fn run_shown(
    program: &str,
    args: &str,
    admin: bool,
) -> Result<Option<i32>, telepad_domain::programs::RunError> {
    use telepad_domain::programs::RunError;
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_CANCELLED, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND,
    };
    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    };
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, INFINITE, WaitForSingleObject,
    };
    use windows_sys::Win32::UI::Shell::{
        SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
        ShellExecuteExW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let path = std::path::Path::new(program);
    let (var, folder) = match program {
        "winget.exe" => ("LOCALAPPDATA", r"Microsoft\WindowsApps"),
        _ => ("SystemRoot", "System32"),
    };
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        let root = std::env::var_os(var).ok_or(RunError::NotFound)?;
        std::path::PathBuf::from(root).join(folder).join(path)
    };
    // `winget.exe` is an alias: a link that cannot be followed.
    if path.symlink_metadata().is_err() {
        return Err(RunError::NotFound);
    }
    let wide = |s: &std::ffi::OsStr| -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        s.encode_wide().chain([0]).collect()
    };
    let file = wide(path.as_os_str());
    let folder = wide(path.parent().unwrap_or(&path).as_os_str());
    let args = wide(args.as_ref());
    let runas = wide("runas".as_ref());
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: if admin {
            runas.as_ptr()
        } else {
            std::ptr::null()
        },
        lpFile: file.as_ptr(),
        lpParameters: args.as_ptr(),
        lpDirectory: folder.as_ptr(),
        nShow: SW_SHOWNORMAL,
        ..Default::default()
    };
    // SAFETY: the texts are NUL-terminated and outlive the call, `cbSize` is
    // the size of `info`; COM is left only if this thread entered it.
    let (started, error) = unsafe {
        let com = CoInitializeEx(
            std::ptr::null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        );
        let ok = ShellExecuteExW(&mut info) != 0;
        let error = std::io::Error::last_os_error();
        if com >= 0 {
            CoUninitialize();
        }
        (ok, error)
    };
    if !started {
        return Err(match error.raw_os_error().map(|c| c as u32) {
            Some(ERROR_CANCELLED) => RunError::Refused,
            Some(ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) => RunError::NotFound,
            _ => RunError::Other(error.to_string()),
        });
    }
    if info.hProcess.is_null() {
        return Ok(None);
    }
    let mut code = 0u32;
    // SAFETY: `hProcess` is the valid handle this call got, closed once.
    let known = unsafe {
        WaitForSingleObject(info.hProcess, INFINITE);
        let known = GetExitCodeProcess(info.hProcess, &mut code) != 0;
        CloseHandle(info.hProcess);
        known
    };
    Ok(known.then_some(code as i32))
}

#[cfg(all(test, target_os = "windows"))]
mod run_shown_tests {
    use super::run_shown;
    use telepad_domain::programs::RunError;

    #[test]
    fn waits_for_the_program_and_gives_its_code() {
        let gone = run_shown(r"C:\no such folder\un.exe", "/S", false);
        assert_eq!(gone, Err(RunError::NotFound));
        // `where` without an argument it knows ends with an error code.
        assert_eq!(run_shown("where.exe", "/Q where.exe", false), Ok(Some(0)));
        assert_eq!(
            run_shown("where.exe", "/Q no-such-name-1", false),
            Ok(Some(1))
        );
    }
}

#[cfg(not(target_os = "windows"))]
pub fn run_shown(
    _: &str,
    _: &str,
    _: bool,
) -> Result<Option<i32>, telepad_domain::programs::RunError> {
    Err(telepad_domain::programs::RunError::Other(
        "only on Windows".into(),
    ))
}
