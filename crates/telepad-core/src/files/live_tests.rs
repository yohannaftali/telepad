//! Against a real SSH server: set `TELEPAD_TEST_SSH` to
//! `<ssh config path>|<alias with SFTP>|<alias without SFTP>` (the Docker
//! image in `tests/sshd`; CI starts it). Skipped when unset. Works in a
//! throwaway folder under the login user's home.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use super::sftp::{self, Sftp};
use super::transfer::{self, Decision, Direction};
use super::{fallback, rsync};
use crate::collector::SshSettings;
use crate::config::HostEntry;

fn lab() -> Option<(SshSettings, HostEntry, HostEntry)> {
    let v = std::env::var("TELEPAD_TEST_SSH").ok()?;
    let mut it = v.split('|');
    let cfg = PathBuf::from(it.next()?);
    let a = HostEntry {
        identity_file: Some("set in the config".into()),
        ..HostEntry::new(it.next()?.parse().ok()?)
    };
    let b = HostEntry {
        identity_file: Some("set in the config".into()),
        ..HostEntry::new(it.next()?.parse().ok()?)
    };
    Some((SshSettings::new(cfg), a, b))
}

fn local_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("telepad-live-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Bytes that are not all the same, more than one SFTP chunk window.
fn sample(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 7 + i / 251) as u8).collect()
}

#[test]
fn sftp_list_transfer_plan_and_operations() {
    let Some((s, host, _)) = lab() else {
        eprintln!("TELEPAD_TEST_SSH not set: skipped");
        return;
    };
    let mut c = Sftp::connect(&s, &host).unwrap();
    let home = c.realpath(".").unwrap();
    assert!(home.starts_with('/'), "{home}");
    // Free space (#250), as `df` says it; a missing folder has none.
    let sp = c.space(&home).expect("OpenSSH announces statvfs");
    lab_sh(
        &s,
        &host,
        &format!(
            "test \"$(df -Pk ~ | awk 'NR==2 {{print $2}}')\" = {}",
            sp.total / 1024
        ),
    );
    assert!(sp.free > 0 && sp.free <= sp.total);
    assert_eq!(c.space("/no/such/folder"), None);
    let base = sftp::join(&home, "telepad live ünï 'test'");
    let _ = c.rmdir(&base);
    c.mkdir(&base, Some(0o755)).unwrap();

    // Upload a folder with an awkward name and a file over the window size.
    let src = local_dir("src");
    let site = src.join("my site");
    std::fs::create_dir_all(site.join("img")).unwrap();
    let big = sample(1_300_000);
    std::fs::write(site.join("big.bin"), &big).unwrap();
    std::fs::write(site.join("img").join("a 'b'.txt"), b"hello").unwrap();
    let opts = transfer::Options::default();
    let cancel = AtomicBool::new(false);
    let sources = vec![(site.display().to_string(), true)];
    let items = transfer::plan(&mut c, Direction::Upload, &sources, &base, &opts, &cancel).unwrap();
    assert_eq!(items.iter().filter(|i| i.is_dir).count(), 2);
    assert!(items.iter().all(|i| i.exists.is_none()));
    let mut bytes = 0;
    let (copied, skipped, failed) = transfer::run(
        &mut c,
        Direction::Upload,
        &items,
        &HashMap::new(),
        &opts,
        &cancel,
        &mut |e| {
            if let transfer::Event::Bytes(n) = e {
                bytes += n;
            }
        },
    );
    assert_eq!((copied, skipped, failed), (4, 0, 0));
    assert_eq!(bytes, big.len() as u64 + 5);

    let remote_site = sftp::join(&base, "my site");
    let list = c.list(&remote_site).unwrap();
    let mut names: Vec<_> = list.iter().map(|e| (e.name.clone(), e.is_dir())).collect();
    names.sort();
    assert_eq!(names, vec![("big.bin".into(), false), ("img".into(), true)]);
    assert_eq!(
        list.iter().find(|e| e.name == "big.bin").unwrap().size,
        big.len() as u64
    );
    assert_eq!(list[0].owner, "telepad");

    // Second plan sees the existing files; decisions decide.
    let again = transfer::plan(&mut c, Direction::Upload, &sources, &base, &opts, &cancel).unwrap();
    let conflicts: Vec<usize> = again
        .iter()
        .enumerate()
        .filter(|(_, i)| !i.is_dir && i.exists.is_some())
        .map(|(n, _)| n)
        .collect();
    assert_eq!(conflicts.len(), 2);
    let skip_all: HashMap<usize, Decision> =
        conflicts.iter().map(|&n| (n, Decision::Skip)).collect();
    let (copied, skipped, _) = transfer::run(
        &mut c,
        Direction::Upload,
        &again,
        &skip_all,
        &opts,
        &cancel,
        &mut |_| {},
    );
    assert_eq!(
        (copied, skipped),
        (0, 4),
        "2 folders exist, 2 files skipped"
    );
    let newer: HashMap<usize, Decision> = conflicts
        .iter()
        .map(|&n| (n, Decision::NewerOnly))
        .collect();
    let (copied, _, _) = transfer::run(
        &mut c,
        Direction::Upload,
        &again,
        &newer,
        &opts,
        &cancel,
        &mut |_| {},
    );
    assert_eq!(copied, 0, "times were kept on upload, so nothing is newer");

    // Download it back and compare.
    let dst = local_dir("dst");
    let back = transfer::plan(
        &mut c,
        Direction::Download,
        &[(remote_site.clone(), true)],
        &dst.display().to_string(),
        &opts,
        &cancel,
    )
    .unwrap();
    let (copied, _, failed) = transfer::run(
        &mut c,
        Direction::Download,
        &back,
        &HashMap::new(),
        &opts,
        &cancel,
        &mut |_| {},
    );
    assert_eq!((copied, failed), (4, 0));
    assert_eq!(
        std::fs::read(dst.join("my site").join("big.bin")).unwrap(),
        big
    );
    assert_eq!(
        std::fs::read(dst.join("my site").join("img").join("a 'b'.txt")).unwrap(),
        b"hello"
    );
    assert!(!dst.join("my site").join("big.bin.telepad-part").exists());

    // A cancelled upload leaves nothing behind (no part file, old file kept).
    let stop_up = AtomicBool::new(true);
    let one = vec![(site.join("big.bin").display().to_string(), false)];
    let up_again = transfer::plan(
        &mut c,
        Direction::Upload,
        &one,
        &remote_site,
        &opts,
        &cancel,
    )
    .unwrap();
    let all: HashMap<usize, Decision> = [(0, Decision::Overwrite)].into();
    let (copied, _, _) = transfer::run(
        &mut c,
        Direction::Upload,
        &up_again,
        &all,
        &opts,
        &stop_up,
        &mut |_| {},
    );
    assert_eq!(copied, 0);
    let names: Vec<String> = c
        .list(&remote_site)
        .unwrap()
        .into_iter()
        .map(|e| e.name)
        .collect();
    assert!(
        !names.iter().any(|n| n.ends_with(".telepad-part")),
        "{names:?}"
    );
    assert_eq!(
        c.stat(&sftp::join(&remote_site, "big.bin")).unwrap().size,
        Some(big.len() as u64)
    );

    // Cancel stops a transfer.
    let stop = AtomicBool::new(true);
    let mut sink = Vec::new();
    assert!(
        c.download(
            &sftp::join(&remote_site, "big.bin"),
            &mut sink,
            &stop,
            &mut |_| {}
        )
        .unwrap_err()
        .contains("Cancelled")
    );

    // Operations used by #63.
    let f = sftp::join(&remote_site, "big.bin");
    let g = sftp::join(&remote_site, "renamed.bin");
    c.rename(&f, &g).unwrap();
    c.setstat(
        &g,
        sftp::Attrs {
            perm: Some(0o600),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(c.stat(&g).unwrap().perm.map(|p| p & 0o777), Some(0o600));
    assert!(
        c.list("/no/such/folder")
            .unwrap_err()
            .contains("No such file")
    );
    for p in [g, sftp::join(&sftp::join(&remote_site, "img"), "a 'b'.txt")] {
        c.remove(&p).unwrap();
    }
    c.rmdir(&sftp::join(&remote_site, "img")).unwrap();
    c.rmdir(&remote_site).unwrap();
    c.rmdir(&base).unwrap();
    let _ = std::fs::remove_dir_all(&src);
    let _ = std::fs::remove_dir_all(&dst);
}

#[test]
fn hosts_without_sftp_fall_back_to_sh_and_scp() {
    let Some((s, _, host)) = lab() else {
        eprintln!("TELEPAD_TEST_SSH not set: skipped");
        return;
    };
    let err = Sftp::connect(&s, &host).err().expect("no SFTP server");
    assert_eq!(err, super::sftp::SftpError::NoServer, "{err}");
    let (home, entries) = fallback::list(&s, &host, "~").unwrap();
    assert!(home.starts_with('/'));
    let _ = entries;
    let src = local_dir("scp");
    let file = src.join("note one.txt");
    std::fs::write(&file, b"made-up note").unwrap();
    let cancel = AtomicBool::new(false);
    let remote = sftp::join(&home, "note one.txt");
    fallback::copy(&s, &host, true, &file.display().to_string(), &home, &cancel).unwrap();
    let (_, entries) = fallback::list(&s, &host, &home).unwrap();
    let up = entries.iter().find(|e| e.name == "note one.txt").unwrap();
    assert_eq!(up.size, 12);
    // The host's umask decides the mode, never world-writable.
    assert_eq!(up.perm.map(|p| p & 0o002), Some(0), "{:?}", up.perm);
    let back = src.join("back");
    std::fs::create_dir_all(&back).unwrap();
    fallback::copy(
        &s,
        &host,
        false,
        &back.display().to_string(),
        &remote,
        &cancel,
    )
    .unwrap();
    assert_eq!(
        std::fs::read(back.join("note one.txt")).unwrap(),
        b"made-up note"
    );
    let _ = crate::collector::run_script(&s, &host, "rm -f -- \"$HOME/note one.txt\"\n");
    let _ = std::fs::remove_dir_all(&src);
}

#[test]
fn rsync_when_both_sides_have_it() {
    let Some((s, host, _)) = lab() else {
        eprintln!("TELEPAD_TEST_SSH not set: skipped");
        return;
    };
    assert_eq!(rsync::remote_available(&s, &host), Ok(()));
    if let Err(why) = rsync::local_available() {
        eprintln!("{why}: rsync run skipped");
        return;
    }
    let src = local_dir("rsync");
    std::fs::create_dir_all(src.join("site")).unwrap();
    std::fs::write(src.join("site").join("index.html"), b"<p>made up</p>").unwrap();
    let mut c = Sftp::connect(&s, &host).unwrap();
    let home = c.realpath(".").unwrap();
    let cancel = AtomicBool::new(false);
    let sources = vec![src.join("site").display().to_string()];
    let dry = rsync::run(
        &rsync::args(
            &s,
            &host,
            true,
            &sources,
            &home,
            true,
            &transfer::Options::default(),
        ),
        &cancel,
    )
    .unwrap();
    assert!(dry.iter().any(|p| p == "site/index.html"), "{dry:?}");
    assert!(
        c.stat(&sftp::join(&home, "site")).is_err(),
        "dry run changes nothing"
    );
    rsync::run(
        &rsync::args(
            &s,
            &host,
            true,
            &sources,
            &home,
            false,
            &transfer::Options::default(),
        ),
        &cancel,
    )
    .unwrap();
    assert_eq!(
        c.stat(&sftp::join(&home, "site/index.html")).unwrap().size,
        Some(14)
    );

    // Cancel (#314): stopped at once, nothing of it left running here.
    std::fs::write(src.join("site").join("big.bin"), sample(8 << 20)).unwrap();
    let mut slow = rsync::args(
        &s,
        &host,
        true,
        &sources,
        &home,
        false,
        &transfer::Options::default(),
    );
    slow.insert(0, "--bwlimit=200".into());
    let started = std::time::Instant::now();
    std::thread::scope(|t| {
        let job = t.spawn(|| rsync::run(&slow, &cancel));
        std::thread::sleep(std::time::Duration::from_secs(2));
        assert!(!job.is_finished(), "still copying");
        cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(job.join().unwrap(), Err(super::error::FileError::Cancelled));
    });
    assert!(started.elapsed() < std::time::Duration::from_secs(4));
    if cfg!(target_os = "linux") {
        std::thread::sleep(std::time::Duration::from_secs(1));
        let mark = src.display().to_string();
        let left: Vec<String> = std::fs::read_dir("/proc")
            .unwrap()
            .flatten()
            .filter_map(|e| std::fs::read(e.path().join("cmdline")).ok())
            .map(|c| String::from_utf8_lossy(&c).replace('\0', " "))
            .filter(|c| c.contains("rsync") && (c.contains(&mark) || c.contains("--server")))
            .collect();
        assert!(left.is_empty(), "{left:?}");
    }
    assert!(
        c.stat(&sftp::join(&home, "site/big.bin")).is_err(),
        "half a file never has its name"
    );
    lab_sh(&s, &host, "rm -f ~/site/.big.bin.*");
    c.remove(&sftp::join(&home, "site/index.html")).unwrap();
    c.rmdir(&sftp::join(&home, "site")).unwrap();
    let _ = std::fs::remove_dir_all(&src);
}

/// Run a command on the lab host (test setup only).
fn lab_sh(s: &SshSettings, host: &HostEntry, cmd: &str) {
    let st = std::process::Command::new(&s.ssh_program)
        .arg("-F")
        .arg(&s.config_path)
        .args(["-n", "-o", "BatchMode=yes", &host.alias, cmd])
        .status()
        .unwrap();
    assert!(st.success(), "{cmd}");
}

#[test]
fn sftp_file_operations_new_rename_chmod_measure_delete() {
    use super::ops::{self, Measure};
    let Some((s, host, _)) = lab() else {
        eprintln!("TELEPAD_TEST_SSH not set: skipped");
        return;
    };
    let mut c = Sftp::connect(&s, &host).unwrap();
    let home = c.realpath(".").unwrap();
    let cancel = AtomicBool::new(false);
    let find = |c: &mut Sftp, dir: &str, name: &str| {
        c.list(dir)
            .unwrap()
            .into_iter()
            .find(|e| e.name == name)
            .unwrap()
    };
    // Clean a leftover of an earlier failed run.
    if let Ok(Some(e)) = c
        .list(&home)
        .map(|v| v.into_iter().find(|e| e.name == "ops ü 'test'"))
    {
        let _ = ops::Fs::chmod(&mut c, &sftp::join(&home, &e.name), 0o755);
        ops::delete(&mut c, &home, &[e], &cancel);
    }

    ops::new_folder(&mut c, &home, "ops ü 'test'", false).unwrap();
    let base = sftp::join(&home, "ops ü 'test'");
    assert!(
        ops::new_folder(&mut c, &home, "ops ü 'test'", false)
            .unwrap_err()
            .contains("exists")
    );
    assert!(ops::new_folder(&mut c, &base, "../escape", false).is_err());
    ops::new_file(&mut c, &base, "a \"b\".txt", false).unwrap();
    assert!(ops::new_file(&mut c, &base, "a \"b\".txt", false).is_err());
    ops::new_folder(&mut c, &base, "sub", false).unwrap();
    ops::new_file(&mut c, &sftp::join(&base, "sub"), "f", false).unwrap();
    // A link to a folder outside the tree: never followed by delete / chmod.
    lab_sh(
        &s,
        &host,
        "mkdir -p ~/ops-keep && touch ~/ops-keep/precious && chmod 755 ~/ops-keep",
    );
    lab_sh(
        &s,
        &host,
        "ln -s ~/ops-keep \"$HOME/ops ü 'test'/sub/to-keep\"",
    );

    ops::rename(&mut c, &base, "a \"b\".txt", "renamed ü.txt", false).unwrap();
    assert!(
        ops::rename(&mut c, &base, "renamed ü.txt", "sub", false)
            .unwrap_err()
            .contains("exists")
    );
    let names: Vec<String> = c.list(&base).unwrap().into_iter().map(|e| e.name).collect();
    assert!(names.contains(&"renamed ü.txt".to_string()), "{names:?}");

    let e = find(&mut c, &home, "ops ü 'test'");
    assert_eq!(
        ops::measure(&mut c, &home, std::slice::from_ref(&e), &cancel)[0],
        Measure {
            files: 3,
            dirs: 2,
            bytes: c
                .lstat(&sftp::join(&sftp::join(&base, "sub"), "to-keep"))
                .unwrap()
                .size
                .unwrap(),
            partial: false
        }
    );

    let r = ops::chmod(
        &mut c,
        &home,
        std::slice::from_ref(&e),
        0o640,
        true,
        &cancel,
    );
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    let perm = |c: &mut Sftp, p: &str| c.stat(p).unwrap().perm.unwrap() & 0o777;
    assert_eq!(perm(&mut c, &base), 0o640);
    // Without x the folder cannot be entered: give it back to look inside.
    ops::chmod(
        &mut c,
        &home,
        std::slice::from_ref(&e),
        0o750,
        false,
        &cancel,
    );
    assert_eq!(perm(&mut c, &sftp::join(&base, "sub")), 0o750);
    assert_eq!(
        perm(&mut c, &sftp::join(&sftp::join(&base, "sub"), "f")),
        0o640
    );
    assert_eq!(perm(&mut c, &sftp::join(&home, "ops-keep")), 0o755);

    let e = find(&mut c, &home, "ops ü 'test'");
    let r = ops::delete(&mut c, &home, &[e], &cancel);
    assert_eq!(r.errors, Vec::<String>::new());
    assert_eq!(r.done, 1);
    assert!(c.lstat(&base).is_err());
    assert!(
        c.lstat(&sftp::join(&sftp::join(&home, "ops-keep"), "precious"))
            .is_ok()
    );
    lab_sh(&s, &host, "rm -rf ~/ops-keep");
}

#[test]
fn sftp_editor_load_save_conflict_and_links() {
    use super::edit::{self, SaveError};
    use super::text;
    let Some((s, host, _)) = lab() else {
        eprintln!("TELEPAD_TEST_SSH not set: skipped");
        return;
    };
    let mut c = Sftp::connect(&s, &host).unwrap();
    let home = c.realpath(".").unwrap();
    let base = sftp::join(&home, "edit-test");
    lab_sh(&s, &host, "rm -rf ~/edit-test && mkdir ~/edit-test");
    let cancel = AtomicBool::new(false);
    let put = |c: &mut Sftp, p: &str, b: &[u8], perm: u32| {
        let mut src = b;
        c.upload(&mut src, p, Some(perm), &cancel, &mut |_| {})
            .unwrap();
        c.setstat(
            p,
            sftp::Attrs {
                perm: Some(perm),
                ..Default::default()
            },
        )
        .unwrap();
    };
    let p = sftp::join(&base, "app.env");
    put(&mut c, &p, b"A=1\r\nB=2\r\n", 0o640);

    // Load, edit, save: CRLF and mode kept, no part file left.
    let (bytes, st) = edit::read_remote(&mut c, &p).unwrap();
    let doc = text::decode(&bytes).unwrap();
    assert!(doc.crlf && !doc.bom);
    let out = text::encode(&doc.text.replace("B=2", "B=ü"), doc.crlf, doc.bom);
    let st2 = edit::save_remote(&mut c, &p, &out, Some(st)).unwrap();
    assert_eq!(
        edit::read_remote(&mut c, &p).unwrap().0,
        "A=1\r\nB=ü\r\n".as_bytes()
    );
    assert_eq!(c.stat(&p).unwrap().perm.unwrap() & 0o7777, 0o640);
    let names: Vec<String> = c.list(&base).unwrap().into_iter().map(|e| e.name).collect();
    assert_eq!(names, vec!["app.env".to_string()]);

    // Changed on the host meanwhile: refused, the host's text stays.
    put(&mut c, &p, b"A=1\r\nB=changed on the host\r\n", 0o640);
    match edit::save_remote(&mut c, &p, b"mine", Some(st2)) {
        Err(SaveError::Changed(Some(now))) => assert_eq!(now.size, 28),
        other => panic!("{other:?}"),
    }
    assert_eq!(
        edit::read_remote(&mut c, &p).unwrap().0,
        b"A=1\r\nB=changed on the host\r\n"
    );
    edit::save_remote(&mut c, &p, b"overwritten\n", None).unwrap();

    // Through a link: the target changes, the link stays a link.
    lab_sh(&s, &host, "ln -s app.env ~/edit-test/link.env");
    let l = sftp::join(&base, "link.env");
    let (_, lst) = edit::read_remote(&mut c, &l).unwrap();
    edit::save_remote(&mut c, &l, b"via link\n", Some(lst)).unwrap();
    assert_eq!(c.lstat(&l).unwrap().kind(), super::Kind::Link);
    assert_eq!(edit::read_remote(&mut c, &p).unwrap().0, b"via link\n");

    // Binary files and folders are refused with the reason.
    let bin = sftp::join(&base, "x.bin");
    put(&mut c, &bin, b"\x7fELF\x00\x01", 0o644);
    let (b, _) = edit::read_remote(&mut c, &bin).unwrap();
    assert_eq!(text::decode(&b).unwrap_err(), text::DecodeError::Binary);
    assert!(
        edit::read_remote(&mut c, &base)
            .unwrap_err()
            .contains("not a file")
    );
    lab_sh(&s, &host, "rm -rf ~/edit-test");
}

/// Copy and move between two hosts, on one host, and to this computer (#254).
/// `TELEPAD_TEST_SSH2`: alias of a second SFTP host in the same config.
#[test]
fn copies_and_moves_between_hosts() {
    use super::between::{Job, Outcome, plan, run};
    use super::transfer::{Item, Remote, ThisComputer};
    let Some((s, one, _)) = lab() else {
        eprintln!("TELEPAD_TEST_SSH not set: skipped");
        return;
    };
    // Without a second host: two connections to the first.
    let two = std::env::var("TELEPAD_TEST_SSH2").map_or(one.clone(), |a| HostEntry {
        identity_file: Some("set in the config".into()),
        ..HostEntry::new(a.parse().unwrap())
    });
    let no = AtomicBool::new(false);
    let mut a = Sftp::connect(&s, &one).unwrap();
    let mut b = Sftp::connect(&s, &two).unwrap();
    let home = a.realpath(".").unwrap();
    let from = sftp::join(&home, "between from");
    let to = sftp::join(&home, "between to");
    let setup = "rm -rf ~/'between from' ~/'between to'; mkdir ~/'between from' ~/'between to'";
    lab_sh(&s, &one, setup);
    lab_sh(&s, &two, "mkdir -p ~/'between to'");
    lab_sh(
        &s,
        &one,
        "cd ~/'between from' && mkdir -p 'my site/sub' && head -c 3000000 /dev/urandom > 'my site/big.bin' \
         && printf 'a\\nb\\n' > 'my site/sub/run.sh' && chmod 750 'my site/sub/run.sh' \
         && ln -s sub 'my site/link' && cp 'my site/big.bin' ../big.check",
    );
    let go = |a: &mut dyn Remote, b: &mut dyn Remote, j: &Job| -> (Vec<Item>, Outcome) {
        let items = if j.same {
            plan(a, None, j, &no)
        } else {
            plan(a, Some(b), j, &no)
        }
        .unwrap();
        let o = run(a, b, j, &items, &HashMap::new(), &no, &mut |_| {});
        (items, o)
    };
    // A copy between two connections: contents, modes and times.
    let site = sftp::join(&from, "my site");
    let job = Job {
        sources: vec![(site.clone(), true)],
        dest: to.clone(),
        ..Default::default()
    };
    let (_, o) = go(&mut a, &mut b, &job);
    assert_eq!((o.copied, o.failed), (4, 0), "folder, big, sub, run.sh");
    let there = sftp::join(&to, "my site");
    let old = a.stat(&sftp::join(&site, "sub/run.sh")).unwrap();
    let new = b.stat(&sftp::join(&there, "sub/run.sh")).unwrap();
    assert_eq!((new.size, new.mtime), (old.size, old.mtime));
    assert_eq!(new.perm.map(|p| p & 0o777), Some(0o750));
    let mut x = Vec::new();
    let mut y = Vec::new();
    a.download(&sftp::join(&site, "big.bin"), &mut x, &no, &mut |_| {})
        .unwrap();
    b.download(&sftp::join(&there, "big.bin"), &mut y, &no, &mut |_| {})
        .unwrap();
    assert!(x == y && x.len() == 3_000_000);
    // A move to this computer: gone there, whole here; the link stays.
    let dir = local_dir("between");
    let job = Job {
        sources: vec![(site.clone(), true)],
        dest: dir.display().to_string(),
        mv: true,
        to_local: true,
        ..Default::default()
    };
    let (_, o) = go(&mut a, &mut ThisComputer, &job);
    assert_eq!((o.failed, o.kept.len()), (1, 1), "the link and its folder");
    assert_eq!(std::fs::read(dir.join("my site/big.bin")).unwrap(), x);
    lab_sh(
        &s,
        &one,
        "test \"$(ls -A ~/'between from/my site')\" = link",
    );
    // On one host: a rename, and a copy beside the original.
    let mut a2 = Sftp::connect(&s, &two).unwrap();
    let job = Job {
        sources: vec![(there.clone(), true)],
        dest: to.clone(),
        same: true,
        ..Default::default()
    };
    let (_, o) = go(&mut b, &mut a2, &job);
    assert_eq!((o.copied, o.failed), (4, 0));
    lab_sh(&s, &two, "mkdir ~/'between to/into'");
    let copy = sftp::join(&to, "my site - Copy");
    let job = Job {
        sources: vec![(copy, true)],
        dest: sftp::join(&to, "into"),
        mv: true,
        same: true,
        ..Default::default()
    };
    let (items, o) = go(&mut b, &mut a2, &job);
    assert!(
        items.len() == 1 && items[0].whole,
        "same file system: {items:?}"
    );
    assert_eq!(o.renamed.len(), 1);
    lab_sh(
        &s,
        &two,
        "cd ~/'between to' && test -f 'into/my site - Copy/sub/run.sh' && test ! -e 'my site - Copy'",
    );
    // To another file system of the host: copied, then deleted.
    lab_sh(&s, &two, "rm -rf /dev/shm/tp254; mkdir /dev/shm/tp254");
    let job = Job {
        sources: vec![(sftp::join(&to, "into/my site - Copy"), true)],
        dest: "/dev/shm/tp254".into(),
        mv: true,
        same: true,
        ..Default::default()
    };
    let (items, o) = go(&mut b, &mut a2, &job);
    assert!(items.iter().all(|i| !i.whole), "{items:?}");
    assert_eq!((o.failed, o.kept.len()), (0, 0));
    lab_sh(
        &s,
        &two,
        "test -f '/dev/shm/tp254/my site - Copy/big.bin' && test ! -e ~/'between to/into/my site - Copy'; r=$?; \
         rm -rf /dev/shm/tp254 ~/'between to' ~/'between from' ~/big.check; exit $r",
    );
    lab_sh(
        &s,
        &one,
        "rm -rf ~/'between to' ~/'between from' ~/big.check",
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A swap over SFTP, whose rename refuses names that exist (#257).
#[test]
fn batch_rename_swaps_on_a_host() {
    use super::undo;
    let Some((s, host, _)) = lab() else {
        eprintln!("TELEPAD_TEST_SSH not set: skipped");
        return;
    };
    let mut c = Sftp::connect(&s, &host).unwrap();
    let home = c.realpath(".").unwrap();
    let dir = sftp::join(&home, "batch 257");
    lab_sh(
        &s,
        &host,
        "rm -rf ~/'batch 257'; mkdir ~/'batch 257' && cd ~/'batch 257' && echo a > a && echo b > b && echo c > c",
    );
    let p = |a: &str, b: &str| (a.to_string(), b.to_string());
    let no = AtomicBool::new(false);
    let pairs = [p("a", "b"), p("b", "a"), p("c", "C")];
    let r = super::ops::rename_many(&mut c, &dir, &pairs, false, &no).unwrap();
    assert_eq!((r.done, r.errors.len()), (3, 0), "{:?}", r.errors);
    let check = |text: &str| {
        lab_sh(
            &s,
            &host,
            &format!("cd ~/'batch 257' && test \"$(cat *)\" = \"{text}\""),
        )
    };
    lab_sh(
        &s,
        &host,
        "cd ~/'batch 257' && test \"$(cat a b C | tr -d '\\n')\" = bac",
    );
    let u = undo::apply(&mut c, &r.changes, false, &no);
    assert!(u.errors.is_empty(), "{:?}", u.errors);
    check("a\nb\nc".replace("\\n", "\n").as_str());
    lab_sh(
        &s,
        &host,
        "test \"$(ls -A ~/'batch 257' | wc -l)\" -eq 3; r=$?; rm -rf ~/'batch 257'; exit $r",
    );
}

/// Search on a host (#253): the BusyBox / GNU script, names, filters,
/// content, a search text that looks like code, cancel.
#[test]
fn search_on_a_host() {
    use super::search::{Query, remote};
    let Some((s, host, _)) = lab() else {
        eprintln!("TELEPAD_TEST_SSH not set: skipped");
        return;
    };
    lab_sh(
        &s,
        &host,
        "chmod -R u+rwx ~/s253 2>/dev/null; rm -rf ~/s253; mkdir -p ~/s253/a/b ~/s253/locked && cd ~/s253 \
         && printf 'one\\nthe Due Date $(id)\\n' > a/notes.txt && echo x > a/b/notes.md \
         && head -c 9000000 /dev/zero > a/big.log && printf 'due date $(id)\\000x' > a/bin.dat \
         && ln -s / a/root-link && touch locked/hidden.txt && chmod 000 locked",
    );
    let mut c = Sftp::connect(&s, &host).unwrap();
    let root = sftp::join(&c.realpath(".").unwrap(), "s253");
    let no = AtomicBool::new(false);
    let run = |text: &str| {
        let q = Query::parse(text, 0).unwrap();
        let mut hits = Vec::new();
        let st = remote(&s, &host, &root, &q, &no, &mut |v| hits.extend(v)).unwrap();
        let mut names: Vec<String> = hits.iter().map(|h| h.name.clone()).collect();
        names.sort();
        (names, hits, st)
    };
    let (names, hits, st) = run("notes");
    assert_eq!(names, ["notes.md", "notes.txt"]);
    assert!(
        hits.iter()
            .all(|h| h.mtime.is_some() && h.path.starts_with(&root))
    );
    assert_eq!(st.denied, 1, "the locked folder is counted");
    assert_eq!(run("*.log size:>1mb").0, ["big.log"]);
    assert_eq!(run("type:folder").0, ["a", "b", "locked"]);
    assert_eq!(
        run("root-link").0,
        ["root-link"],
        "a link is found, not followed"
    );
    let (names, hits, st) = run(r#"content:"due date $(id)""#);
    assert_eq!(names, ["notes.txt"]);
    assert_eq!(hits[0].line.as_ref().map(|l| l.0), Some(2));
    assert_eq!((st.big, st.binary), (1, 1));
    let stop = AtomicBool::new(true);
    let q = Query::parse("notes", 0).unwrap();
    let st = remote(&s, &host, &root, &q, &stop, &mut |_| {}).unwrap();
    assert!(st.cancelled);
    let gone = remote(&s, &host, "/no/such/folder", &q, &no, &mut |_| {});
    assert!(gone.unwrap_err().contains("cannot open"));
    lab_sh(&s, &host, "chmod 700 ~/s253/locked; rm -rf ~/s253");
}

/// Disk use and checksums on a host (#259): the shell route, the SFTP
/// route, an unreadable folder, a path that looks like code.
#[test]
fn disk_use_and_checksums_on_a_host() {
    use super::{checksum, usage};
    let Some((s, host, _)) = lab() else {
        eprintln!("TELEPAD_TEST_SSH not set: skipped");
        return;
    };
    lab_sh(
        &s,
        &host,
        "chmod -R u+rwx ~/u259 2>/dev/null; rm -rf ~/u259; mkdir -p ~/u259/a/b ~/u259/locked ~/u259/'$(id)' \
         && cd ~/u259 && head -c 3000 /dev/zero > a/x && head -c 1000 /dev/zero > a/b/y \
         && printf abc > '$(id)/abc' && ln -s / a/root-link && touch locked/z && chmod 000 locked",
    );
    let mut c = Sftp::connect(&s, &host).unwrap();
    let root = sftp::join(&c.realpath(".").unwrap(), "u259");
    let no = AtomicBool::new(false);
    let sc = usage::remote(&s, &host, &root, &no, &mut |_| {})
        .unwrap()
        .expect("BusyBox stat");
    let r = &sc.root;
    let link = r
        .at(&["a".into()])
        .unwrap()
        .children
        .iter()
        .find(|c| c.name == "root-link")
        .unwrap()
        .bytes;
    assert_eq!(r.bytes, 4003 + link, "{r:#?}");
    assert_eq!((r.denied, sc.partial()), (1, true));
    assert_eq!(r.children[0].name, "a");
    assert_eq!(r.at(&["a".into(), "b".into()]).unwrap().bytes, 1000);
    // The same over SFTP.
    let sc2 = usage::over_sftp(&mut c, &root, &no, &mut |_| {});
    assert_eq!(
        (
            sc2.root.bytes,
            sc2.root.files,
            sc2.root.dirs,
            sc2.root.denied
        ),
        (r.bytes, r.files, r.dirs, 1)
    );
    // Checksums: sha256sum on the host, and read back over SFTP.
    let p = sftp::join(&root, "$(id)/abc");
    let sums = checksum::remote(&s, &host, &p, &no)
        .unwrap()
        .expect("BusyBox sha256sum");
    assert_eq!(
        sums.sha256,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(sums.md5, "900150983cd24fb0d6963f7d28e17f72");
    let mut h = checksum::Hasher::default();
    c.download(&p, &mut h, &no, &mut |_| {}).unwrap();
    assert_eq!(h.finish("sftp").sha256, sums.sha256);
    let gone = checksum::remote(&s, &host, &sftp::join(&root, "nope"), &no);
    assert!(gone.unwrap_err().contains("not a file"));
    lab_sh(&s, &host, "chmod 700 ~/u259/locked; rm -rf ~/u259");
}

/// Archives on a host (#258): packed from the host over SFTP, copied here,
/// listed, extracted back through `.telepad-part`, a link left out.
#[test]
fn archives_to_and_from_a_host() {
    use super::archive::{self, Decision, Format};
    use super::transfer::Remote;
    let Some((s, host, _)) = lab() else {
        eprintln!("TELEPAD_TEST_SSH not set: skipped");
        return;
    };
    lab_sh(
        &s,
        &host,
        "rm -rf ~/a258; mkdir -p ~/a258/src/sub ~/a258/out && cd ~/a258 \
         && printf hello > src/a.txt && head -c 300000 /dev/urandom > src/sub/r.bin \
         && ln -s /etc/passwd src/link",
    );
    let mut c = Sftp::connect(&s, &host).unwrap();
    let root = sftp::join(&c.realpath(".").unwrap(), "a258");
    let no = AtomicBool::new(false);
    let here = std::env::temp_dir().join(format!("telepad-live-arch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&here);
    std::fs::create_dir_all(&here).unwrap();
    for format in [Format::Zip, Format::TarGz] {
        let packed = here.join(format!("p.{}", format.label()));
        let rep = archive::compress(
            &mut c,
            &root,
            &["src".to_string()],
            format,
            std::fs::File::create(&packed).unwrap(),
            &here,
            &no,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!((rep.files, rep.bytes), (2, 300_005));
        assert_eq!(
            rep.skipped.len(),
            1,
            "the link is left out: {:?}",
            rep.skipped
        );
        let ix = archive::index(&packed, &no, &mut |_| {}).unwrap();
        assert_eq!(ix.format, format);
        let mut p = archive::plan(&ix, "src", &[], false).unwrap();
        let out = sftp::join(&root, "out");
        for f in &p.files {
            if let Some((size, t)) = c.exists(&sftp::join(&out, &f.rel)) {
                p.existing.push((f.rel.clone(), size, t));
            }
        }
        let rep = archive::extract(
            &packed,
            &ix,
            &p,
            None,
            &mut c,
            &out,
            Decision::Overwrite,
            &no,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!((rep.files, rep.errors.len()), (2, 0), "{rep:?}");
    }
    lab_sh(
        &s,
        &host,
        "cd ~/a258 && cmp src/sub/r.bin out/sub/r.bin && cmp src/a.txt out/a.txt \
         && ! ls out | grep -q telepad-part && rm -rf ~/a258",
    );
    std::fs::remove_dir_all(&here).unwrap();
}

/// The transfer queue on a host (#256): parts go on in both directions, Keep
/// both, many small files over one and over several connections (timed),
/// SHA-256 of many files in one script.
#[test]
fn queue_resume_parallel_and_verify_on_a_host() {
    use super::checksum;
    use super::transfer::{Control, Event, Options, Remote, run_many};
    let Some((s, host, _)) = lab() else {
        eprintln!("TELEPAD_TEST_SSH not set: skipped");
        return;
    };
    let mut c = Sftp::connect(&s, &host).unwrap();
    let root = sftp::join(&c.realpath(".").unwrap(), "q256");
    lab_sh(&s, &host, "rm -rf ~/q256; mkdir -p ~/q256/one ~/q256/many");
    let here = local_dir("q256");
    let no = AtomicBool::new(false);
    let ctl = Control {
        cancel: &no,
        pause: &no,
    };
    let bin = Options {
        mode: transfer::TransferMode::Binary,
        ..Default::default()
    };
    let none = HashMap::new();

    // Upload, then download, each from a part of 700 000 bytes.
    let data: Vec<u8> = (0..2_000_000u32).map(|i| (i * 7 % 253) as u8).collect();
    std::fs::write(here.join("big.bin"), &data).unwrap();
    let part = sftp::join(&root, "big.bin.telepad-part");
    c.upload(&mut &data[..700_000], &part, None, &no, &mut |_| {})
        .unwrap();
    let up = |c: &mut Sftp, src: &str, is_dir, dest: &str| {
        let src = vec![(here.join(src).display().to_string(), is_dir)];
        transfer::plan(c, Direction::Upload, &src, dest, &bin, &no).unwrap()
    };
    let mut items = up(&mut c, "big.bin", false, &root);
    assert_eq!(items[0].part, Some(700_000));
    items[0].resume = true;
    let mut chunks = vec![];
    let mut note = |e| {
        if let Event::Bytes(n) = e {
            chunks.push(n);
        }
    };
    let r = run_many(
        &mut c,
        None,
        Direction::Upload,
        &items,
        &none,
        &bin,
        &ctl,
        &mut note,
    );
    assert_eq!(r, (1, 0, 0));
    assert_eq!(
        (chunks[0], chunks.iter().sum::<u64>()),
        (700_000, 2_000_000)
    );
    let far = sftp::join(&root, "big.bin");
    let back = here.join("back");
    std::fs::create_dir_all(&back).unwrap();
    std::fs::write(back.join("big.bin.telepad-part"), &data[..700_000]).unwrap();
    let to = back.display().to_string();
    let from = [(far.clone(), false)];
    let mut items = transfer::plan(&mut c, Direction::Download, &from, &to, &bin, &no).unwrap();
    assert_eq!(items[0].part, Some(700_000));
    items[0].resume = true;
    let r = run_many(
        &mut c,
        None,
        Direction::Download,
        &items,
        &none,
        &bin,
        &ctl,
        &mut |_| {},
    );
    assert_eq!(r, (1, 0, 0));
    assert!(std::fs::read(back.join("big.bin")).unwrap() == data);

    // Keep both.
    let items = up(&mut c, "big.bin", false, &root);
    let both: HashMap<usize, Decision> = [(0, Decision::KeepBoth)].into();
    run_many(
        &mut c,
        None,
        Direction::Upload,
        &items,
        &both,
        &bin,
        &ctl,
        &mut |_| {},
    );
    let second = sftp::join(&root, "big (2).bin");
    assert_eq!(c.stat(&second).unwrap().size, Some(2_000_000));

    // Many small files, one connection and four.
    std::fs::create_dir_all(here.join("small")).unwrap();
    for i in 0..200 {
        std::fs::write(here.join(format!("small/f{i}")), vec![i as u8; 2000]).unwrap();
    }
    let open = || -> Result<Box<dyn Remote>, String> { Ok(Box::new(Sftp::connect(&s, &host)?)) };
    for (n, dest) in [(1, "one"), (4, "many")] {
        let opts = Options {
            parallel: n,
            ..bin.clone()
        };
        let items = up(&mut c, "small", true, &sftp::join(&root, dest));
        let t = std::time::Instant::now();
        let r = run_many(
            &mut c,
            Some(&open),
            Direction::Upload,
            &items,
            &none,
            &opts,
            &ctl,
            &mut |_| {},
        );
        eprintln!("200 small files over {n} connection(s): {:?}", t.elapsed());
        assert_eq!(r, (201, 0, 0));
    }
    lab_sh(
        &s,
        &host,
        "cd ~/q256 && diff -r one many && ! find . -name '*.telepad-part' | grep -q .",
    );

    // Verify: the host's digests in one script; a changed copy is named.
    lab_sh(&s, &host, "printf x >> ~/q256/many/small/f7");
    let pairs: Vec<checksum::Pair> = ["f6", "f7"]
        .iter()
        .map(|n| {
            let a = here.join("small").join(n).display().to_string();
            (
                n.to_string(),
                a,
                sftp::join(&root, &format!("many/small/{n}")),
            )
        })
        .collect();
    let theirs: Vec<String> = pairs.iter().map(|p| p.2.clone()).collect();
    let sums = checksum::remote_many(&s, &host, &theirs, &no).unwrap();
    assert!(sums.is_some(), "BusyBox has sha256sum");
    for given in [sums, None] {
        let bad = checksum::verify(&pairs, given, &mut c, &no);
        assert_eq!(bad.len(), 1);
        assert_eq!(bad[0].0, 1);
        assert!(bad[0].1.contains(checksum::DIFFERS));
    }
    lab_sh(&s, &host, "rm -rf ~/q256");
    std::fs::remove_dir_all(&here).unwrap();
}
