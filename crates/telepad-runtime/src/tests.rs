use std::time::Duration;

use telepad_app::db::{DbEffect, DbMsg};
use telepad_app::files::{FmMsg, Side};

use super::*;

/// No window; the file dialogs it was asked to open wait for the test.
#[derive(Default)]
struct NoWindow {
    dialogs: Mutex<Vec<Dialog>>,
}

impl Window for NoWindow {
    fn repaint(&self) {}
    fn focused(&self) -> bool {
        true
    }
    fn copy_text(&self, _: String) {}
    fn open_dialog(&self, dialog: Dialog) {
        self.dialogs.lock().unwrap().push(dialog);
    }
    fn close(&self) {}
    fn pdf_fonts(&self) -> Vec<Arc<[u8]>> {
        vec![]
    }
}

/// The real runtime without a window, on throwaway files.
struct Rig {
    win: Arc<NoWindow>,
    rt: Runtime,
    st: State,
    dir: std::path::PathBuf,
    /// One live test at a time: together they pass the 10 logins sshd
    /// allows to be under way (MaxStartups).
    _turn: std::sync::MutexGuard<'static, ()>,
}

static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl Rig {
    fn new(config: &str, name: &str) -> Self {
        let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("telepad-rig-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = |n: &str| Some(dir.join(n).display().to_string());
        let mut st = State::default();
        let win = Arc::new(NoWindow::default());
        let rt = Runtime::start(
            win.clone(),
            &mut st,
            Some(config),
            p("t.db").as_deref(),
            p("p.db").as_deref(),
            p("h.db").as_deref(),
            p("u.db").as_deref(),
        );
        Rig {
            win,
            rt,
            st,
            dir,
            _turn: turn,
        }
    }

    fn send(&mut self, m: FmMsg) {
        self.rt.dispatch(&mut self.st, Msg::Files(m));
    }

    fn wait(&mut self, what: &str, done: impl Fn(&State) -> bool) {
        let t = Instant::now();
        while !done(&self.st) {
            assert!(
                t.elapsed() < Duration::from_secs(20),
                "waiting for {what}: {:?}",
                self.st
                    .model
                    .files
                    .iter()
                    .map(|f| (&f.error, &f.notice, &f.op_errors))
                    .collect::<Vec<_>>()
            );
            std::thread::sleep(Duration::from_millis(20));
            self.rt.frame(&mut self.st);
        }
    }

    /// Open a host's file window and wait for both lists.
    fn open(&mut self, alias: &str) -> FmId {
        self.send(FmMsg::Open(alias.into()));
        let n = self.st.model.files.len() - 1;
        self.wait("the lists", |s| {
            let f = &s.model.files[n];
            [&f.local, &f.remote]
                .iter()
                .all(|p| !p.path.is_empty() && !p.loading)
        });
        self.st.model.files[n].id
    }

    fn go(&mut self, id: FmId, side: Side, path: &str) {
        let p = path.to_string();
        self.send(FmMsg::Navigate {
            id,
            side,
            path: p.clone(),
        });
        self.wait(path, |s| {
            let f = s.model.files.iter().find(|f| f.id == id).unwrap();
            f.pane(side).path == p && !f.pane(side).loading
        });
    }

    fn select(&mut self, id: FmId, side: Side, names: &[&str]) {
        let d = self.st.drafts.files.get_mut(&id).unwrap();
        *d.selected_mut(side) = names.iter().map(|n| n.to_string()).collect();
    }

    /// The last transfer of a window has ended; its state.
    fn finished(&mut self, id: FmId) -> telepad_app::files::TState {
        let at = |s: &State| s.model.files.iter().position(|f| f.id == id).unwrap();
        self.wait("the transfer", |s| {
            let f = &s.model.files[at(s)];
            f.transfers.last().is_some_and(|t| t.state.finished())
                && !f.local.loading
                && !f.remote.loading
        });
        let f = &self.st.model.files[at(&self.st)];
        f.transfers.last().unwrap().state.clone()
    }

    fn names(&self, id: FmId, side: Side) -> Vec<&str> {
        let f = self.st.model.files.iter().find(|f| f.id == id).unwrap();
        let v = f.pane(side).sorted(true, "");
        v.iter().map(|e| e.name.as_str()).collect()
    }
}

/// A password store that answers slowly (a locked keyring) and notes the
/// thread each call came from.
struct SlowVault {
    threads: std::sync::Mutex<Vec<thread::ThreadId>>,
}

impl SlowVault {
    fn wait(&self) {
        if let Ok(mut t) = self.threads.lock() {
            t.push(thread::current().id());
        }
        thread::sleep(Duration::from_millis(400));
    }
}

impl vault::Vault for SlowVault {
    fn available(&self) -> Result<(), String> {
        self.wait();
        Ok(())
    }
    fn db_load(&self, _: &str) -> Result<Option<telepad_core::secret::Secret>, String> {
        self.wait();
        Ok(None)
    }
    fn db_save(&self, _: &str, _: &telepad_core::secret::Secret) -> Result<(), String> {
        self.wait();
        Ok(())
    }
    fn db_forget(&self, _: &str) -> Result<(), String> {
        self.wait();
        Ok(())
    }
    fn token_load(&self, _: &str) -> Result<Option<telepad_core::secret::Secret>, String> {
        self.wait();
        Ok(None)
    }
    fn token_save(&self, _: &str, _: &telepad_core::secret::Secret) -> Result<(), String> {
        self.wait();
        Ok(())
    }
    fn token_forget(&self, _: &str) -> Result<(), String> {
        self.wait();
        Ok(())
    }
    fn rdp_saved(&self, _: &str) -> bool {
        self.wait();
        true
    }
    fn rdp_save(&self, _: &str, _: &str, _: &str) -> Result<(), String> {
        self.wait();
        Ok(())
    }
    fn rdp_forget(&self, _: &str) -> Result<(), String> {
        self.wait();
        Ok(())
    }
}

/// #299: the password store is never asked on the UI thread; the answers
/// come back as messages.
#[test]
fn the_password_store_is_asked_off_the_ui_thread() {
    use telepad_app::portainer::{PtEffect, PtMsg};
    let config = std::env::temp_dir().join(format!("telepad-vault-{}", std::process::id()));
    std::fs::write(&config, "").unwrap();
    let mut rig = Rig::new(&config.display().to_string(), "vault");
    let slow = Arc::new(SlowVault {
        threads: Default::default(),
    });
    rig.rt.vault = slow.clone();
    let effects = [
        Effect::RdpCredCheck {
            address: "192.0.2.10".into(),
        },
        Effect::RdpCredSave {
            address: "192.0.2.10".into(),
            user: "admin".into(),
            password: telepad_core::secret::Secret::new("x"),
        },
        Effect::RdpCredForget {
            address: "192.0.2.10".into(),
        },
        Effect::Db(DbEffect::Forget {
            id: 1,
            key: "made-up".into(),
        }),
        Effect::Portainer(PtEffect::Delete("made-up".into())),
    ];
    let start = Instant::now();
    for e in effects {
        assert!(rig.rt.run(e).is_none(), "answered later, not at once");
    }
    assert!(
        start.elapsed() < Duration::from_millis(300),
        "the UI thread waited {:?}",
        start.elapsed()
    );
    let mut answers = Vec::new();
    while answers.len() < 5 {
        match rig.rt.rx.recv_timeout(Duration::from_secs(10)) {
            Ok(
                m @ (Msg::RdpCredState { .. }
                | Msg::Db(DbMsg::Forgotten { .. })
                | Msg::Portainer(PtMsg::Saved(_))),
            ) => answers.push(m),
            Ok(_) => {}
            Err(e) => panic!("only {} answers: {e}", answers.len()),
        }
    }
    let me = thread::current().id();
    let threads = slow.threads.lock().unwrap();
    assert!(!threads.is_empty());
    assert!(threads.iter().all(|t| *t != me), "asked on the UI thread");
    drop(threads);
    let _ = std::fs::remove_file(&config);
    let _ = std::fs::remove_dir_all(&rig.dir);
}

/// #315: work that panics still answers, with the error, and the runtime
/// goes on.
#[test]
fn a_crashed_job_answers_with_an_error() {
    let config = std::env::temp_dir().join(format!("telepad-crash-{}", std::process::id()));
    std::fs::write(&config, "").unwrap();
    let rig = Rig::new(&config.display().to_string(), "crash");
    let next = || loop {
        match rig.rt.rx.recv_timeout(Duration::from_secs(10)) {
            Ok(Msg::Notice(n)) => break n,
            Ok(_) => {}
            Err(e) => panic!("no answer: {e}"),
        }
    };
    rig.rt.background(Msg::Notice, || panic!("made up"));
    assert!(next().ends_with("made up"));
    rig.rt
        .background(Msg::Notice, || Msg::Notice("fine".into()));
    assert_eq!(next(), "fine");
    let _ = std::fs::remove_file(&config);
    let _ = std::fs::remove_dir_all(&rig.dir);
}

/// #313: applying an import returns at once; the answer comes as a message.
#[test]
fn an_import_is_applied_off_the_ui_thread() {
    use telepad_app::config::{CfgEffect, CfgMsg};
    let config = std::env::temp_dir().join(format!("telepad-apply-{}", std::process::id()));
    std::fs::write(&config, "Host web-01\n  HostName 192.0.2.10\n").unwrap();
    let mut rig = Rig::new(&config.display().to_string(), "apply");
    let load = CfgEffect::Load {
        workspaces: Default::default(),
        strategy: Default::default(),
        paused: vec![],
    };
    let Some(Msg::Config(CfgMsg::Loaded(Ok(read)))) = rig.rt.run(Effect::Config(load)) else {
        panic!("settings are read");
    };
    let history: Vec<_> = (0..20_000)
        .map(|i| telepad_core::history::Entry {
            at: Some(unix_now() - i),
            host: "web-01".into(),
            title: format!("made-up {i}"),
            ..Default::default()
        })
        .collect();
    let start = Instant::now();
    let none = rig.rt.run(Effect::Config(CfgEffect::Apply {
        config: Box::new(read.config),
        mode: telepad_core::store::ImportMode::Merge,
        history,
    }));
    let back = start.elapsed();
    assert!(none.is_none(), "answered later, not at once");
    let answer = loop {
        match rig.rt.rx.recv_timeout(Duration::from_secs(60)) {
            Ok(Msg::Config(CfgMsg::Applied(r))) => break r.unwrap(),
            Ok(_) => {}
            Err(e) => panic!("no answer: {e}"),
        }
    };
    let whole = start.elapsed();
    assert!(back < whole / 4, "waited {back:?} of {whole:?}");
    assert_eq!(answer.history_added, 20_000);
    assert!(!answer.backups.is_empty());
    rig.rt.shutdown();
    let _ = std::fs::remove_file(&config);
    let _ = std::fs::remove_dir_all(&rig.dir);
}

/// Against the lab hosts of `TELEPAD_TEST_SSH` / `TELEPAD_TEST_SSH2`
/// (see telepad-core `files/live_tests.rs`).
#[test]
fn live_file_windows_copy_and_move() {
    use telepad_app::files::TState;
    let (Ok(v), Ok(two)) = (
        std::env::var("TELEPAD_TEST_SSH"),
        std::env::var("TELEPAD_TEST_SSH2"),
    ) else {
        eprintln!("TELEPAD_TEST_SSH / TELEPAD_TEST_SSH2 not set: skipped");
        return;
    };
    let mut it = v.split('|');
    let (config, one) = (it.next().unwrap(), it.next().unwrap());
    let mut r = Rig::new(config, "move");
    let (l, h) = (Side::Local, Side::Remote);
    let work = r.dir.join("work");
    std::fs::create_dir_all(work.join("site/sub")).unwrap();
    std::fs::write(work.join("site/sub/a.txt"), "hello").unwrap();
    std::fs::write(work.join("one.txt"), "1").unwrap();
    let work_s = work.display().to_string();
    let done = |n| TState::Done {
        copied: n,
        skipped: 0,
        failed: 0,
    };

    let a = r.open(one);
    let home = r.st.model.files[0].remote_home.clone();
    let name = "rig 254".to_string();
    let op = telepad_app::files::OpKind::NewFolder;
    r.send(FmMsg::Ask { id: a, side: h, op });
    r.st.drafts.files.get_mut(&a).unwrap().name = name.clone();
    r.send(FmMsg::Confirm(a));
    r.wait("the new folder", |s| {
        s.model.files[0].dialog.is_none() && !s.model.files[0].remote.loading
    });
    let there = format!("{home}/{name}");
    r.go(a, h, &there);
    r.go(a, l, &work_s);

    // A folder moved to the host: asked first, then gone here.
    r.select(a, l, &["site", "one.txt"]);
    r.send(FmMsg::MoveOver { id: a, side: l });
    assert!(r.st.model.files[0].dialog.is_some());
    r.send(FmMsg::Confirm(a));
    assert_eq!(r.finished(a), done(4));
    assert_eq!(r.names(a, h), ["site", "one.txt"]);
    assert!(r.names(a, l).is_empty() && std::fs::read_dir(&work).unwrap().count() == 0);

    // Duplicate on the host, then one file into a folder of it.
    r.select(a, h, &["one.txt"]);
    r.send(FmMsg::Duplicate { id: a, side: h });
    assert_eq!(r.finished(a), done(1));
    assert_eq!(r.names(a, h), ["site", "one - Copy.txt", "one.txt"]);
    r.send(FmMsg::Drop {
        id: a,
        from: h,
        names: vec!["one.txt".into()],
        to: h,
        into: Some("site".into()),
        mv: true,
    });
    assert_eq!(r.finished(a), done(1));
    assert_eq!(r.names(a, h), ["site", "one - Copy.txt"]);

    // Cut there, pasted into the window of another host.
    let b = r.open(&two);
    let home2 = r.st.model.files[1].remote_home.clone();
    r.go(b, h, &home2);
    r.st.model.file_clip = Some(telepad_app::files::Clip {
        alias: one.to_string(),
        sources: vec![(format!("{there}/one - Copy.txt"), false)],
        cut: true,
        text: "x".into(),
    });
    r.send(FmMsg::Pasted {
        id: b,
        side: h,
        files: vec![],
        text: "x".into(),
    });
    assert_eq!(r.finished(b), done(1));
    assert!(r.names(b, h).contains(&"one - Copy.txt"));
    r.wait("the first window", |s| !s.model.files[0].remote.loading);
    assert_eq!(r.names(a, h), ["site"], "listed again without asking");

    // Clean up the lab.
    for (id, names) in [(b, "one - Copy.txt"), (a, "rig 254")] {
        if id == a {
            r.go(a, h, &home);
        }
        r.select(id, h, &[names]);
        let op = telepad_app::files::OpKind::Delete;
        r.send(FmMsg::Ask { id, side: h, op });
        r.send(FmMsg::Confirm(id));
        r.wait("the delete", |s| {
            s.model
                .files
                .iter()
                .all(|f| f.dialog.is_none() && !f.remote.loading)
        });
        assert!(!r.names(id, h).contains(&names));
    }
    let dir = r.dir.clone();
    drop(r);
    let _ = std::fs::remove_dir_all(dir);
}

impl Rig {
    fn op(&mut self, id: FmId, side: Side, op: telepad_app::files::OpKind, name: &str) {
        self.send(FmMsg::Ask { id, side, op });
        self.st.drafts.files.get_mut(&id).unwrap().name = name.into();
        self.send(FmMsg::Confirm(id));
        self.settle();
    }

    fn undo(&mut self, id: FmId, redo: bool) -> Vec<String> {
        self.send(if redo {
            FmMsg::Redo(id)
        } else {
            FmMsg::Undo(id)
        });
        self.settle();
        let f = self.st.model.files.iter().find(|f| f.id == id).unwrap();
        f.op_errors.clone()
    }

    fn settle(&mut self) {
        self.wait("the operation", |s| {
            s.model.files.iter().all(|f| {
                f.undoing.is_none()
                    && f.dialog.as_ref().is_none_or(|d| !d.busy)
                    && !f.local.loading
                    && !f.remote.loading
            })
        });
    }
}

#[test]
fn live_file_windows_undo() {
    use telepad_app::files::OpKind;
    let Ok(v) = std::env::var("TELEPAD_TEST_SSH") else {
        eprintln!("TELEPAD_TEST_SSH not set: skipped");
        return;
    };
    let mut it = v.split('|');
    let (config, one) = (it.next().unwrap(), it.next().unwrap());
    let mut r = Rig::new(config, "undo");
    let h = Side::Remote;
    let a = r.open(one);
    let home = r.st.model.files[0].remote_home.clone();
    r.op(a, h, OpKind::NewFolder, "rig 255");
    r.go(a, h, &format!("{home}/rig 255"));
    for n in ["a", "b"] {
        r.op(a, h, OpKind::NewFile, n);
    }
    // Rename, permissions, and two files into a new folder.
    r.select(a, h, &["a"]);
    r.op(a, h, OpKind::Rename, "c");
    r.select(a, h, &["b"]);
    r.send(FmMsg::Ask {
        id: a,
        side: h,
        op: OpKind::Permissions,
    });
    r.st.drafts.files.get_mut(&a).unwrap().mode_text = "600".into();
    r.send(FmMsg::Confirm(a));
    r.settle();
    r.select(a, h, &["b", "c"]);
    r.op(a, h, OpKind::MoveToNew, "box");
    assert_eq!(r.names(a, h), ["box"]);
    let mode = |r: &Rig| {
        let v = &r.st.model.files[0].remote.entries;
        v.iter().find(|e| e.name == "b").unwrap().perm.unwrap() & 0o777
    };
    assert!(r.undo(a, false).is_empty());
    assert_eq!((r.names(a, h), mode(&r)), (vec!["b", "c"], 0o600));
    assert!(r.undo(a, false).is_empty());
    assert_ne!(mode(&r), 0o600);
    assert!(r.undo(a, false).is_empty());
    assert_eq!(r.names(a, h), ["a", "b"]);
    // Forward again, all of it.
    for _ in 0..3 {
        assert!(r.undo(a, true).is_empty());
    }
    assert_eq!(r.names(a, h), ["box"]);
    for _ in 0..3 {
        assert!(r.undo(a, false).is_empty());
    }
    // Batch rename by rule.
    r.select(a, h, &["a", "b"]);
    r.send(FmMsg::Ask {
        id: a,
        side: h,
        op: OpKind::Rename,
    });
    let rules = &mut r.st.drafts.files.get_mut(&a).unwrap().batch;
    rules.prefix = "n".into();
    r.send(FmMsg::Confirm(a));
    r.settle();
    assert_eq!(r.names(a, h), ["na", "nb"]);
    assert!(r.undo(a, false).is_empty());
    assert_eq!(r.names(a, h), ["a", "b"]);
    // The new files, then their folder: gone as they came.
    for _ in 0..2 {
        assert!(r.undo(a, false).is_empty());
    }
    assert!(r.names(a, h).is_empty());
    r.go(a, h, &home);
    assert!(r.undo(a, false).is_empty());
    assert!(!r.names(a, h).contains(&"rig 255"));
    assert!(r.st.model.files[0].undo.is_empty());
    let dir = r.dir.clone();
    drop(r);
    let _ = std::fs::remove_dir_all(dir);
}

/// Thumbnails of a host's pictures (#260), a broken one among them.
#[test]
fn live_thumbnails() {
    let Ok(v) = std::env::var("TELEPAD_TEST_SSH") else {
        eprintln!("TELEPAD_TEST_SSH not set: skipped");
        return;
    };
    let mut it = v.split('|');
    let (config, one) = (it.next().unwrap(), it.next().unwrap());
    let mut r = Rig::new(config, "thumbs");
    let program = r.rt.ssh.clone().unwrap().ssh_program;
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="80"/>"#;
    let st = std::process::Command::new(&program)
        .args(["-F", config, "-n", "-o", "BatchMode=yes", one])
        .arg(format!(
            "rm -rf ~/t260; mkdir ~/t260 && cd ~/t260 && echo '{svg}' > a.svg && echo no > b.png"
        ))
        .status()
        .unwrap();
    assert!(st.success());
    let id = r.open(one);
    let side = Side::Remote;
    let dir = format!("{}/t260", r.st.model.files[0].remote_home);
    r.go(id, side, &dir);
    r.send(FmMsg::ThumbsOn { id, side, on: true });
    let names = ["a.svg", "b.png"].map(String::from).into();
    r.send(FmMsg::ThumbsWant { id, side, names });
    r.wait("both", |s| s.model.files[0].thumbs.asked[&side].is_empty());
    let f = &r.st.model.files[0];
    let get = |n: &str| {
        let e = f.remote.entries.iter().find(|e| e.name == n).unwrap();
        f.thumbs.get(side, &format!("{dir}/{n}"), e).unwrap()
    };
    assert_eq!(get("a.svg").map(|t| (t.width, t.height)), Some((160, 40)));
    assert!(
        get("b.png").is_none(),
        "broken: no picture, not asked again"
    );
    let _ = std::fs::remove_dir_all(&r.dir);
}

/// #256 through the runtime: pause in the middle of a file, Verify of
/// text and binary copies, Retry after a failure.
#[test]
fn live_transfer_queue() {
    let Ok(v) = std::env::var("TELEPAD_TEST_SSH") else {
        eprintln!("TELEPAD_TEST_SSH not set: skipped");
        return;
    };
    let mut it = v.split('|');
    let (config, one) = (it.next().unwrap(), it.next().unwrap());
    let mut r = Rig::new(config, "queue");
    let program = r.rt.ssh.clone().unwrap().ssh_program;
    let sh = |cmd: &str| {
        let st = std::process::Command::new(&program)
            .args(["-F", config, "-n", "-o", "BatchMode=yes", one, cmd])
            .status()
            .unwrap();
        assert!(st.success(), "{cmd}");
    };
    sh("rm -rf ~/rq256; mkdir ~/rq256");
    let src = r.dir.join("up");
    std::fs::create_dir_all(src.join("sub")).unwrap();
    let size = 120_000_000usize;
    std::fs::write(src.join("big.bin"), vec![7u8; size]).unwrap();
    std::fs::write(src.join("sub/a.conf"), b"a\r\nb\r\n").unwrap();
    std::fs::write(src.join("sub/b.bin"), b"a\r\nb\r\n").unwrap();
    let id = r.open(one);
    let home = r.st.model.files[0].remote_home.clone();
    r.go(id, Side::Local, &src.display().to_string());
    r.go(id, Side::Remote, &format!("{home}/rq256"));
    r.st.model.files[0].opts.verify = true;
    let copy = |r: &mut Rig, name: &str| {
        let names = vec![name.to_string()];
        let from = Side::Local;
        r.send(FmMsg::Copy { id, from, names });
    };
    copy(&mut r, "big.bin");
    let bytes = |s: &State| s.model.files[0].transfers[0].bytes_done;
    r.wait("some bytes", |s| bytes(s) > 0);
    let transfer = r.st.model.files[0].transfers[0].id;
    r.send(FmMsg::Pause {
        id,
        transfer,
        on: true,
    });
    let still = |r: &mut Rig| {
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(25));
            r.rt.frame(&mut r.st);
        }
        bytes(&r.st)
    };
    let held = still(&mut r);
    assert!(held < size as u64, "paused before the end");
    assert_eq!(still(&mut r), held, "nothing moves while paused");
    r.send(FmMsg::Pause {
        id,
        transfer,
        on: false,
    });
    let ok = |copied| telepad_app::files::TState::Done {
        copied,
        skipped: 0,
        failed: 0,
    };
    assert_eq!(r.finished(id), ok(1));
    assert_eq!(r.st.model.files[0].transfers[0].verified, Some(1));
    copy(&mut r, "sub");
    assert_eq!(r.finished(id), ok(3));
    let t = r.st.model.files[0].transfers.last().unwrap();
    assert_eq!(
        (t.verified, t.errors.len()),
        (Some(2), 0),
        "text and binary"
    );
    // A folder that cannot be written, then can: Retry.
    sh("cd ~/rq256 && rm sub/a.conf sub/b.bin && chmod 555 sub");
    copy(&mut r, "sub");
    let s = r.finished(id);
    assert!(
        matches!(s, telepad_app::files::TState::Done { failed: 2, .. }),
        "{s:?}"
    );
    sh("chmod 755 ~/rq256/sub");
    let transfer = r.st.model.files[0].transfers.last().unwrap().id;
    r.send(FmMsg::RetryTransfer { id, transfer });
    let s = r.finished(id);
    assert!(
        matches!(
            s,
            telepad_app::files::TState::Done {
                copied: 2,
                failed: 0,
                ..
            }
        ),
        "{s:?}"
    );
    sh("cd ~/rq256/sub && [ $(wc -c < b.bin) = 6 ] && [ $(wc -c < a.conf) = 4 ] && rm -rf ~/rq256");
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[test]
fn live_file_windows_preview() {
    use telepad_app::files::PvState;
    use telepad_core::files::preview::Shown;
    let Ok(v) = std::env::var("TELEPAD_TEST_SSH") else {
        eprintln!("TELEPAD_TEST_SSH not set: skipped");
        return;
    };
    let mut it = v.split('|');
    let (config, one) = (it.next().unwrap(), it.next().unwrap());
    let mut r = Rig::new(config, "preview");
    let h = Side::Remote;
    let a = r.open(one);
    let home = r.st.model.files[0].remote_home.clone();
    let made = std::process::Command::new(&r.rt.ssh.clone().unwrap().ssh_program)
        .args(["-F", config, "-n", "-o", "BatchMode=yes", one])
        .arg("rm -rf ~/pv252; mkdir ~/pv252 && cd ~/pv252 && i=0; while [ $i -lt 40000 ]; do echo \"line $i of a long log\"; i=$((i+1)); done > big.log && printf '# Hi\\n' > a.md && printf 'x' > small.txt")
        .status()
        .unwrap();
    assert!(made.success());
    r.go(a, h, &format!("{home}/pv252"));
    let show = |r: &mut Rig, name: &str| {
        r.send(FmMsg::PreviewOpen {
            id: a,
            side: h,
            name: name.into(),
            quick: true,
        });
        r.wait(name, |s| {
            !matches!(
                s.model.files[0].preview.as_ref().map(|p| &p.state),
                Some(PvState::Loading)
            )
        });
        r.st.model.files[0].preview.clone().unwrap().state
    };
    // Only the start of a long file, then the same connection again.
    let PvState::Ready(v) = show(&mut r, "big.log") else {
        panic!("{:?}", r.st.model.files[0].preview)
    };
    let Shown::Text { text, part, .. } = &*v else {
        panic!()
    };
    assert!(*part && text.starts_with("line 0 ") && text.ends_with('\n'));
    assert!(text.len() <= 256 * 1024);
    let PvState::Ready(v) = show(&mut r, "small.txt") else {
        panic!()
    };
    assert!(matches!(&*v, Shown::Text { text, part: false, .. } if text == "x"));
    // Load anyway: all of it.
    r.send(FmMsg::PreviewClose(a));
    show(&mut r, "big.log");
    r.send(FmMsg::PreviewFull(a));
    r.wait("all of it", |s| {
        matches!(
            s.model.files[0].preview.as_ref().map(|p| &p.state),
            Some(PvState::Ready(_))
        )
    });
    let st = r.st.model.files[0].preview.clone().unwrap().state;
    let PvState::Ready(v) = st else { panic!() };
    assert!(matches!(&*v, Shown::Text { part: false, text, .. } if text.contains("line 39999 ")));
    let PvState::Ready(v) = show(&mut r, "a.md") else {
        panic!()
    };
    assert!(matches!(&*v, Shown::Markdown { .. }));
    let _ = std::process::Command::new(&r.rt.ssh.clone().unwrap().ssh_program)
        .args([
            "-F",
            config,
            "-n",
            "-o",
            "BatchMode=yes",
            one,
            "rm -rf ~/pv252",
        ])
        .status();
    let dir = r.dir.clone();
    drop(r);
    let _ = std::fs::remove_dir_all(dir);
}

/// A runtime on throwaway files with an inventory of one made-up host.
fn dialog_rig(name: &str) -> Rig {
    let dir = std::env::temp_dir().join(format!("telepad-dlg-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let config = dir.join("config");
    std::fs::write(&config, "Host demo-a\n  HostName 192.0.2.10\n").unwrap();
    let rig = Rig::new(&config.display().to_string(), name);
    let _ = std::fs::remove_dir_all(dir);
    rig
}

impl Rig {
    fn msg(&mut self, m: Msg) {
        self.rt.dispatch(&mut self.st, m);
    }

    /// The one dialog the window was asked to open.
    fn dialog(&self) -> Dialog {
        let mut all = self.win.dialogs.lock().unwrap();
        assert_eq!(all.len(), 1);
        all.remove(0)
    }

    fn end(self) {
        let dir = self.dir.clone();
        drop(self);
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// #337: `dispatch` only asks for the dialog; Telepad goes on while it is
/// open, and the zip is written after the choice.
#[test]
fn export_goes_on_while_its_dialog_is_open() {
    use telepad_app::config::CfgMsg;
    let mut r = dialog_rig("export");
    for history in [false, true] {
        r.st.drafts.config.with_history = history;
        r.msg(Msg::Config(CfgMsg::Export));
        let dialog = r.dialog();
        for _ in 0..3 {
            r.rt.frame(&mut r.st);
        }
        assert!(r.st.model.config.busy.is_some());
        // The button again: no second dialog.
        r.msg(Msg::Config(CfgMsg::Export));
        assert!(r.win.dialogs.lock().unwrap().is_empty());

        let zip = r.dir.join(format!("all-{history}.zip"));
        dialog.choose(Some(zip.clone()));
        r.wait("the export", |s| s.model.config.busy.is_none());
        assert_eq!(r.st.model.config.error, None);
        let read = telepad_core::config_bundle::read_zip(&zip).unwrap();
        assert_eq!(read.config.inventory.hosts.len(), 1);
    }
    r.end();
}

/// Cancel, and a dialog that never opened (no window any more), both give the
/// button back.
#[test]
fn a_cancelled_or_lost_dialog_ends_the_export() {
    use telepad_app::config::CfgMsg;
    let mut r = dialog_rig("cancel");
    for lost in [false, true] {
        r.msg(Msg::Config(CfgMsg::Export));
        let dialog = r.dialog();
        if lost {
            drop(dialog);
        } else {
            dialog.choose(None);
        }
        r.wait("the end", |s| s.model.config.busy.is_none());
        assert_eq!(r.st.model.config.error, None);
    }
    r.end();
}

/// Another page asks while a dialog is open: it is told so, and the open
/// dialog still answers its own page.
#[test]
fn one_dialog_at_a_time() {
    use telepad_app::config::CfgMsg;
    let mut r = dialog_rig("one");
    r.msg(Msg::Export);
    let first = r.dialog();
    r.msg(Msg::Config(CfgMsg::PickImport));
    assert!(r.win.dialogs.lock().unwrap().is_empty());
    assert_eq!(r.st.model.config.busy, None);
    r.rt.frame(&mut r.st);
    let said = |s: &State, what: &str| {
        s.model
            .message
            .as_ref()
            .is_some_and(|(t, _)| t.contains(what))
    };
    assert!(said(&r.st, "still open"));

    let out = r.dir.join("hosts.json");
    first.choose(Some(out.clone()));
    r.wait("the hosts", |s| said(s, "hosts.json"));
    assert!(std::fs::read_to_string(out).unwrap().contains("demo-a"));
    r.end();
}

/// The page that asked is gone when the answer comes: nothing happens.
#[test]
fn an_answer_for_a_closed_page_is_dropped() {
    let mut r = dialog_rig("late");
    r.msg(Msg::AddHost);
    r.msg(Msg::EditorBrowseKey);
    let dialog = r.dialog();
    r.msg(Msg::EditorClose);
    dialog.choose(Some(r.dir.join("id_demo")));
    r.rt.frame(&mut r.st);
    assert!(r.st.drafts.editor.is_none());
    assert!(r.rt.picking.is_none());
    r.end();
}
