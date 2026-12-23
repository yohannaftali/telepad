//! Executes [`Effect`]s and turns their results into [`Msg`]s, for any
//! [`Window`] (#274: no GUI toolkit in here). Nothing else in the app touches the database, ssh, the network, files, the
//! clipboard or the OS. Slow work (collection, update check/download) runs on
//! background threads; the rest is quick and runs inline.

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

mod config_page;
mod db;
mod file_workers;
mod files;
mod history_log;
mod hostsync;
mod keys;
mod portainer;
mod schedule;
mod security;
mod vault;
mod workspaces;

use telepad_app::db::DbId;
use telepad_app::files::FmId;
use telepad_app::{Effect, Msg, State};
use telepad_core::authorized_keys;
use telepad_core::collector::{self, Collector, SshSettings};
use telepad_core::db::tunnel;
use telepad_core::history;
use telepad_core::prefs::WorkspacePrefs;
use telepad_core::store;
use telepad_core::update::{self, Updater, relaunch};
use telepad_core::{Workspace, open_workspace, platform};

use self::config_page::export;
use self::db::{DbWorker, cancel, read_import};
use self::file_workers::{FileWorker, archive_dir};
use self::history_log::HistCmd;
use self::schedule::{StrategyCmd, ping_all};
use self::security::SEC_JOBS;

const WORKERS: usize = 12;

/// What the runtime needs from the window that shows Telepad. Called from any
/// thread, so none of it may wait for the window.
pub trait Window: Send + Sync {
    /// Something changed: call [`Runtime::frame`] and draw soon.
    fn repaint(&self);
    /// The window is the one in front.
    fn focused(&self) -> bool;
    fn copy_text(&self, text: String);
    /// Close the window; Telepad ends (its new version has started).
    fn close(&self);
    /// Font files a PDF export embeds (#153), in fallback order: those the
    /// window draws with.
    fn pdf_fonts(&self) -> Vec<Arc<[u8]>>;
}

pub struct Runtime {
    win: Arc<dyn Window>,
    ws: Option<Workspace>,
    ssh: Option<SshSettings>,
    collector: Option<(Collector, Receiver<collector::Update>)>,
    /// Results of background threads other than the collector.
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    /// One worker thread per database window; dropping it closes the connection.
    db: HashMap<DbId, DbWorker>,
    /// File windows: browse worker (one SFTP connection) and transfer cancel flags.
    files: HashMap<FmId, FileWorker>,
    /// `preference.db` writer (#94): writes off the UI thread, latest first.
    prefs: Option<(Sender<WorkspacePrefs>, thread::JoinHandle<()>)>,
    /// `history.db` (#100): one thread writes and reads it, in order.
    history: Option<(Sender<HistCmd>, thread::JoinHandle<()>)>,
    /// `update.db` (#122): one thread writes it, in order.
    strategy: Option<(Sender<StrategyCmd>, thread::JoinHandle<()>)>,
    /// `preference.db` / `history.db` stay readable by others (#110).
    permission_notes: Vec<String>,
    /// The import being written (#313); closing waits for it.
    applying: Option<thread::JoinHandle<()>>,
    /// Every configuration file (#226, Config page).
    paths: Option<telepad_core::config_bundle::Paths>,
    /// Security jobs (#235-#240): free slots (at most [`SEC_JOBS`] run at
    /// once) and hunts that were cancelled.
    sec_slots: Arc<(Mutex<usize>, std::sync::Condvar)>,
    sec_cancel: Arc<Mutex<std::collections::BTreeSet<u64>>>,
    /// Effects run so far: a tick that ran none changed nothing (#296).
    ran: u64,
    /// The OS password store, used only from worker threads (#299).
    vault: Arc<dyn vault::Vault>,
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

impl Runtime {
    /// Open the database and start the collector; reports through `state`.
    pub fn start(
        win: Arc<dyn Window>,
        state: &mut State,
        cli_config: Option<&str>,
        cli_db: Option<&str>,
        cli_prefs: Option<&str>,
        cli_history: Option<&str>,
        cli_update_db: Option<&str>,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        let mut rt = Self {
            win,
            ws: None,
            ssh: None,
            collector: None,
            tx,
            rx,
            db: HashMap::new(),
            files: HashMap::new(),
            prefs: None,
            history: None,
            strategy: None,
            permission_notes: Vec::new(),
            applying: None,
            paths: None,
            sec_slots: Arc::new((Mutex::new(SEC_JOBS), std::sync::Condvar::new())),
            sec_cancel: Arc::new(Mutex::new(Default::default())),
            ran: 0,
            vault: Arc::new(vault::OsVault),
        };
        match open_workspace(cli_config, cli_db) {
            Ok(ws) => {
                let ssh = ws.settings();
                rt.paths = Some(telepad_core::config_bundle::Paths::for_db(
                    ws.store.path(),
                    &ws.ssh_config,
                    cli_config,
                    cli_prefs,
                    cli_history,
                    cli_update_db,
                ));
                let repaint = rt.win.clone();
                rt.collector = Some(Collector::start(
                    ssh.clone(),
                    WORKERS,
                    Arc::new(move || repaint.repaint()),
                ));
                let started = Msg::Started {
                    db_path: ws.store.path().to_path_buf(),
                    ssh_config_path: ws.ssh_config.clone(),
                    imported_from: ws.imported_from.clone(),
                    update_config: ws.store.update_config().map_err(|e| e.to_string()),
                    ui_prefs: ws.store.ui_prefs().unwrap_or_default(),
                    prefs: rt.open_prefs(ws.store.path(), cli_prefs, &ws.store),
                    strategy: rt.open_strategy(ws.store.path(), cli_update_db),
                };
                let newer_schema = ws.store.newer_schema();
                let history_error = rt.open_history(ws.store.path(), cli_history).err();
                // Database files others can read (#110): said once, not fatal.
                let mut notes: Vec<String> = ws
                    .store
                    .permission_warning()
                    .map(str::to_string)
                    .into_iter()
                    .collect();
                notes.append(&mut rt.permission_notes);
                rt.ssh = Some(ssh);
                rt.ws = Some(ws);
                rt.dispatch(state, started);
                if let Some(v) = newer_schema {
                    rt.dispatch(state, Msg::NewerDb(v));
                }
                if let Some(e) = history_error {
                    rt.dispatch(state, Msg::Notice(format!("History is not kept: {e}")));
                }
                for n in notes {
                    rt.dispatch(state, Msg::Notice(n));
                }
                if let Ok(alias) = std::env::var("TELEPAD_SELECT") {
                    rt.dispatch(state, Msg::SelectAlias(alias));
                }
            }
            Err(telepad_core::OpenError::NewerSchema(n)) => rt.dispatch(state, Msg::FatalNewer(n)),
            Err(telepad_core::OpenError::Other(e)) => rt.dispatch(state, Msg::Fatal(e)),
        }
        rt
    }

    /// Feed background results and the frame tick into `update`.
    ///
    /// Whether the model may have changed: something arrived, the number of
    /// hosts being read changed, or the tick started work. A tick that did
    /// none of these leaves the window as it was (#296).
    pub fn frame(&mut self, state: &mut State) -> bool {
        let mut incoming = Vec::new();
        if let Some((_, rx)) = &self.collector {
            incoming.extend(rx.try_iter().map(Msg::Collected));
        }
        incoming.extend(self.rx.try_iter());
        let arrived = !incoming.is_empty();
        for msg in incoming {
            self.dispatch(state, msg);
        }
        let busy = self.collector.as_ref().map_or(0, |(c, _)| c.busy());
        let (before, ran) = (state.model.busy, self.ran);
        self.dispatch(state, Msg::Tick { busy });
        arrived || before != busy || self.ran != ran
    }

    /// Run `msg` through `update`, then its effects, then the messages those
    /// produce, until nothing is left.
    pub fn dispatch(&mut self, state: &mut State, msg: Msg) {
        let mut queue = VecDeque::from([msg]);
        while let Some(msg) = queue.pop_front() {
            for effect in telepad_app::update(state, msg, Instant::now()) {
                if let Some(next) = self.run(effect) {
                    queue.push_back(next);
                }
            }
        }
    }

    fn run(&mut self, effect: Effect) -> Option<Msg> {
        self.ran += 1;
        match effect {
            Effect::LoadHosts => {
                let ws = self.ws.as_ref()?;
                let ssh_config_error = ws
                    .sync_ssh_config()
                    .err()
                    .map(|e| format!("Cannot write {}: {e}", ws.ssh_config.display()));
                // Groups and clusters come with the hosts (#144, #145).
                let sets = telepad_core::config::SetKind::ALL
                    .iter()
                    .map(|&k| ws.store.sets(k).map(|v| (k, v)))
                    .collect::<Result<_, _>>()
                    .map_err(|e| e.to_string());
                let _ = self
                    .tx
                    .send(Msg::Sets(telepad_app::sets::StMsg::Loaded(sets)));
                // Registered Portainers come with the hosts (#171).
                let _ = self
                    .tx
                    .send(Msg::Portainer(telepad_app::portainer::PtMsg::Loaded(
                        ws.store.portainers().map_err(|e| e.to_string()),
                    )));
                // Remote Desktop settings come with the hosts (#102).
                let _ = self.tx.send(Msg::RdpLoaded(
                    ws.store.rdp_all().map_err(|e| e.to_string()),
                ));
                let (hosts, refused) = match ws.store.checked_hosts() {
                    Ok((hosts, refused)) => (Ok(hosts), refused),
                    Err(e) => (Err(e.to_string()), Vec::new()),
                };
                Some(Msg::HostsLoaded {
                    hosts,
                    refused,
                    ssh_config_error,
                })
            }
            Effect::Collect(hosts) => {
                if let Some((c, _)) = &self.collector {
                    c.enqueue(hosts);
                }
                None
            }
            Effect::SaveHost(entry) => {
                let ws = self.ws.as_ref()?;
                Some(Msg::HostSaved(
                    ws.store
                        .save_host(&entry)
                        .map(|id| (id, entry.alias.to_string()))
                        .map_err(|e| e.to_string()),
                ))
            }
            Effect::DeleteHost { id, alias } => {
                let ws = self.ws.as_ref()?;
                Some(Msg::HostDeleted {
                    id,
                    alias,
                    result: ws.store.delete_host(id).map_err(|e| e.to_string()),
                })
            }
            Effect::PickImportFile => {
                let path = rfd::FileDialog::new()
                    .set_title("Import hosts (OpenSSH config or JSON host list)")
                    .add_filter("All files", &["*"])
                    .add_filter("JSON", &["json"])
                    .pick_file()?;
                Some(read_import(path))
            }
            Effect::Sets(e) => {
                use telepad_app::sets::{StEffect, StMsg};
                let ws = self.ws.as_mut()?;
                let r = match e {
                    StEffect::Save { kind, old, set } => {
                        ws.store.save_set(kind, old.as_deref(), &set)
                    }
                    StEffect::Delete { kind, name } => ws.store.delete_set(kind, &name),
                    StEffect::Order { kind, names } => ws.store.order_sets(kind, &names),
                    StEffect::Assign { kind, ids, name } => ws.store.assign_set(kind, &ids, &name),
                };
                // The generated ssh config carries the names as comments.
                let r = r
                    .map_err(|e| e.to_string())
                    .and_then(|()| ws.sync_ssh_config());
                Some(Msg::Sets(StMsg::Saved(r)))
            }
            Effect::Portainer(e) => self.run_portainer(e),
            Effect::Config(e) => self.run_config(e),
            Effect::Security(e) => self.run_security(e),
            Effect::SaveOrder(ids) => {
                let ws = self.ws.as_mut()?;
                let saved = ws.store.save_order(&ids).map_err(|e| e.to_string());
                Some(Msg::OrderSaved(saved.and_then(|()| ws.sync_ssh_config())))
            }
            Effect::ReadClipboard => Some(Msg::ClipboardRead(
                arboard::Clipboard::new()
                    .and_then(|mut c| c.get_text())
                    .map_err(|e| e.to_string()),
            )),
            Effect::ReadPasted(text) => {
                let (inventory, problems) = store::parse_pasted(&text);
                Some(Msg::PasteRead {
                    inventory,
                    problems,
                })
            }
            Effect::ReadUserSshConfig => {
                Some(read_import(telepad_core::expand_home("~/.ssh/config")))
            }
            Effect::PreviewImport { inventory, mode } => Some(Msg::ImportPreviewed(
                self.with_store(|s| s.preview_import(&inventory, mode)),
            )),
            Effect::ApplyImport { inventory, mode } => {
                let ws = self.ws.as_mut()?;
                Some(Msg::Imported(
                    ws.store.import(&inventory, mode).map_err(|e| e.to_string()),
                ))
            }
            Effect::PickExportFile => {
                let ws = self.ws.as_ref()?;
                let path = rfd::FileDialog::new()
                    .set_title("Export hosts")
                    .set_file_name("telepad-hosts.json")
                    .add_filter("JSON (re-importable, keeps everything)", &["json"])
                    .add_filter("OpenSSH config", &["config", "conf", "txt"])
                    .save_file()?;
                Some(Msg::Exported(export(ws, &path).map(|n| (n, path))))
            }
            Effect::PickKeyFile(current) => {
                // Start where keys live: ~/.ssh is hidden on macOS/Linux, so a
                // dialog opened in the home folder would not show it.
                let current = telepad_core::expand_home(current.trim());
                let start = current
                    .parent()
                    .filter(|d| !current.as_os_str().is_empty() && d.is_dir())
                    .map(Path::to_path_buf)
                    .or_else(|| Some(telepad_core::expand_home("~/.ssh")).filter(|d| d.is_dir()));
                let mut dialog = rfd::FileDialog::new().set_title("Private key");
                if let Some(dir) = start {
                    dialog = dialog.set_directory(dir);
                }
                dialog.pick_file().map(Msg::KeyPicked)
            }
            Effect::FindKeys => Some(Msg::KeysFound(telepad_core::find_ssh_keys())),
            Effect::OpenSsh(h) => {
                let s = self.ssh.as_ref()?;
                let text = match platform::open_terminal(&s.ssh_program, &s.args(&h, false)) {
                    Ok(()) => format!("Opened SSH session to {}", h.alias),
                    Err(e) => e,
                };
                Some(Msg::Notice(text))
            }
            Effect::OpenRdp(h) => {
                let host = if h.hostname.is_empty() {
                    h.alias.as_str()
                } else {
                    h.hostname.as_str()
                };
                // RDP-only hosts keep their RDP port in `port`.
                let port = if h.access == telepad_core::config::Access::Rdp {
                    h.port
                } else {
                    3389
                };
                let saved = self
                    .ws
                    .as_ref()
                    .and_then(|ws| ws.store.rdp_all().ok())
                    .and_then(|mut m| m.remove(h.alias.as_str()));
                let text = match saved {
                    Some(r) => match platform::open_rdp_with(&r, host, port, &h.alias) {
                        Ok(not) if not.is_empty() => {
                            format!("Opened Remote Desktop to {} with its settings", h.alias)
                        }
                        Ok(not) => format!(
                            "Opened Remote Desktop to {}; not available in this client: {}",
                            h.alias,
                            not.join(", ")
                        ),
                        Err(e) => e,
                    },
                    None => match platform::open_rdp(host, port) {
                        Ok(()) => format!("Opened Remote Desktop to {}", h.alias),
                        Err(e) => e,
                    },
                };
                Some(Msg::Notice(text))
            }
            Effect::SaveRdp { alias, settings } => {
                let ws = self.ws.as_ref()?;
                let r = ws
                    .store
                    .set_rdp(&alias, settings.as_ref())
                    .map_err(|e| e.to_string());
                let _ = self.tx.send(Msg::RdpLoaded(
                    ws.store.rdp_all().map_err(|e| e.to_string()),
                ));
                Some(Msg::RdpSaved(r))
            }
            // Windows Credential Manager, off the UI thread (#299).
            Effect::RdpCredCheck { address } => {
                let v = self.vault.clone();
                let a = address.clone();
                self.background(
                    |e| Msg::RdpCredState {
                        saved: false,
                        address: a,
                        result: Err(e),
                    },
                    move || Msg::RdpCredState {
                        saved: v.rdp_saved(&address),
                        address,
                        result: Ok(String::new()),
                    },
                );
                None
            }
            Effect::RdpCredSave {
                address,
                user,
                password,
            } => {
                let v = self.vault.clone();
                let a = address.clone();
                self.background(
                    |e| Msg::RdpCredState {
                        saved: false,
                        address: a,
                        result: Err(e),
                    },
                    move || {
                        let r = v
                            .rdp_save(&address, &user, password.expose())
                            .map(|()| format!("Saved in Windows Credential Manager for {user}"));
                        Msg::RdpCredState {
                            saved: v.rdp_saved(&address),
                            address,
                            result: r,
                        }
                    },
                );
                None
            }
            Effect::RdpCredForget { address } => {
                let v = self.vault.clone();
                let a = address.clone();
                self.background(
                    |e| Msg::RdpCredState {
                        saved: false,
                        address: a,
                        result: Err(e),
                    },
                    move || {
                        let r = v
                            .rdp_forget(&address)
                            .map(|()| "Removed from Windows Credential Manager".to_string());
                        Msg::RdpCredState {
                            saved: v.rdp_saved(&address),
                            address,
                            result: r,
                        }
                    },
                );
                None
            }
            Effect::PickRdpFile => {
                let path = rfd::FileDialog::new()
                    .set_title("Remote Desktop file")
                    .add_filter("Remote Desktop", &["rdp"])
                    .pick_file()?;
                let r = std::fs::metadata(&path)
                    .map_err(|e| e.to_string())
                    .and_then(|m| {
                        if m.len() > 1 << 20 {
                            Err("too large for a .rdp file".to_string())
                        } else {
                            std::fs::read(&path).map_err(|e| e.to_string())
                        }
                    })
                    .map(|b| {
                        telepad_core::rdp::RdpSettings::parse(&telepad_core::rdp::decode_file(&b))
                    })
                    .map_err(|e| format!("Cannot read {}: {e}", path.display()));
                Some(Msg::RdpPicked(r))
            }
            Effect::ExportRdp { alias, text } => {
                let path = rfd::FileDialog::new()
                    .set_title("Save Remote Desktop file")
                    .set_file_name(format!("{alias}.rdp"))
                    .add_filter("Remote Desktop", &["rdp"])
                    .save_file()?;
                Some(Msg::Notice(
                    match std::fs::write(&path, telepad_core::rdp::encode_file(&text)) {
                        Ok(()) => format!("Saved {}", path.display()),
                        Err(e) => format!("Cannot write {}: {e}", path.display()),
                    },
                ))
            }
            Effect::OpenBmcSetup(h) => {
                let s = self.ssh.as_ref()?;
                let args = collector::bmc_setup_args(s, &h);
                let text = match platform::open_terminal(&s.ssh_program, &args) {
                    Ok(()) => format!(
                        "Opened BMC setup for {}: press Enter there, type your sudo password, then Refresh",
                        h.alias
                    ),
                    Err(e) => e,
                };
                Some(Msg::Notice(text))
            }
            Effect::OpenDockerAction(h, plan) => {
                let s = self.ssh.as_ref()?;
                let args = collector::docker_action_args(s, &h, &plan);
                let text = match platform::open_terminal(&s.ssh_program, &args) {
                    Ok(()) => format!(
                        "Opened a terminal on {}: {} — runs after you confirm there",
                        h.alias,
                        plan.display()
                    ),
                    Err(e) => e,
                };
                Some(Msg::Notice(text))
            }
            Effect::FetchRunInfo(h, c) => {
                let s = self.ssh.clone()?;
                let container = c.name.clone();
                self.background(
                    |e| {
                        Msg::RunInfoLoaded(telepad_core::docker_actions::RunInfo {
                            container,
                            error: Some(e),
                            ..Default::default()
                        })
                    },
                    move || Msg::RunInfoLoaded(collector::fetch_run_info(&s, &h, &c)),
                );
                None
            }
            Effect::CopySshCommand(h) => {
                let s = self.ssh.as_ref()?;
                self.win
                    .copy_text(platform::command_line(&s.ssh_program, &s.args(&h, false)));
                Some(Msg::Notice("SSH command copied to clipboard".into()))
            }
            Effect::CheckUpdate(cfg) => {
                self.background(
                    |e| Msg::UpdateChecked(Err(e)),
                    move || Msg::UpdateChecked(Updater::new(cfg).check()),
                );
                None
            }
            Effect::InstallUpdate(check) => {
                self.background(
                    |e| Msg::UpdateInstalled(Err(e)),
                    move || Msg::UpdateInstalled(update::install(&check)),
                );
                None
            }
            Effect::SaveUpdateConfig(cfg) => Some(Msg::UpdateSettingsSaved(
                self.with_store(|s| s.set_update_config(&cfg)).map(|()| cfg),
            )),
            Effect::SavePrefs(p) => match &self.prefs {
                Some((w, _)) if w.send(p).is_ok() => None,
                _ => Some(Msg::PrefsSaved(Err("preference.db is not open".into()))),
            },
            Effect::SaveStrategy(s) => self.strategy_send(StrategyCmd::Save(s)),
            Effect::SaveFacts(f) => self.strategy_send(StrategyCmd::Facts(Box::new(f))),
            Effect::PruneFacts(keep) => self.strategy_send(StrategyCmd::Prune(keep)),
            Effect::SaveHostPaused { alias, paused } => {
                self.strategy_send(StrategyCmd::HostPaused(alias, paused))
            }
            Effect::Ping(hosts) => {
                self.background(
                    |_| Msg::Pinged(Vec::new()),
                    move || Msg::Pinged(ping_all(&hosts)),
                );
                None
            }
            Effect::SaveUiPrefs(p) => {
                Some(Msg::UiPrefsSaved(self.with_store(|s| s.set_ui_prefs(&p))))
            }
            Effect::ListKeys(hosts) => {
                let s = self.ssh.clone()?;
                let (tx, win) = (self.tx.clone(), self.win.clone());
                self.spawn(Msg::Notice, move || {
                    authorized_keys::list_all(&s, &hosts, WORKERS, |alias, result| {
                        let _ = tx.send(Msg::AkListed { alias, result });
                        win.repaint();
                    });
                });
                None
            }
            Effect::ApplyKey {
                action,
                key,
                hosts,
                group,
            } => {
                let s = self.ssh.clone()?;
                let (tx, win) = (self.tx.clone(), self.win.clone());
                self.spawn(Msg::Notice, move || {
                    authorized_keys::apply_all(
                        &s,
                        &hosts,
                        action,
                        &key,
                        group.as_deref(),
                        WORKERS,
                        |alias, outcome| {
                            let _ = tx.send(Msg::KeyResult { alias, outcome });
                            win.repaint();
                        },
                    );
                });
                None
            }
            Effect::Db(e) => self.run_db(e),
            Effect::HostSync(e) => self.run_hostsync(e),
            Effect::MyKeys(e) => self.run_mykeys(e),
            Effect::Files(e) => self.run_files(e),
            Effect::Logins(e) => self.run_logins(e),
            Effect::CollectLocal { slow } => {
                self.background(
                    move |e| Msg::LocalCollected {
                        result: Err(e),
                        elapsed: std::time::Duration::ZERO,
                        slow,
                    },
                    move || {
                        let start = Instant::now();
                        let result = telepad_core::local::collect(slow).map(Box::new);
                        Msg::LocalCollected {
                            result,
                            elapsed: start.elapsed(),
                            slow,
                        }
                    },
                );
                None
            }
            Effect::OpenLocalTerminal => {
                Some(Msg::Notice(match telepad_core::local::open_terminal() {
                    Ok(()) => "Opened a terminal on this computer".into(),
                    Err(e) => e,
                }))
            }
            Effect::CopyText { text, notice } => {
                self.win.copy_text(text);
                Some(Msg::Notice(notice))
            }
            Effect::CopyJson { data, notice } => {
                self.win
                    .copy_text(telepad_core::table_export::to_json(&data));
                Some(Msg::Notice(notice))
            }
            Effect::ExportTable { data, format } => {
                use telepad_core::table_export::{self as te};
                let now = unix_now();
                let path = rfd::FileDialog::new()
                    .set_title(format!("Export {} as {}", data.title, format.title()))
                    .set_file_name(te::file_name(&data.title, now, format))
                    .add_filter(format.title(), &[format.ext()])
                    .save_file()?;
                let fonts = self.win.pdf_fonts();
                self.background(
                    |e| Msg::Table(telepad_app::grid::TableMsg::Exported(Err(e))),
                    move || {
                        let generated = format!("Telepad · {} UTC", history::format_utc(now));
                        let refs: Vec<&[u8]> = fonts.iter().map(|f| f.as_ref()).collect();
                        let r = te::render(&data, format, &refs, &generated)
                            .and_then(|b| te::write(&path, &b))
                            .map(|()| (data.rows.len(), path));
                        Msg::Table(telepad_app::grid::TableMsg::Exported(r))
                    },
                );
                None
            }
            Effect::OpenUrl(url) => platform::open_url(&url).err().map(Msg::Notice),
            Effect::OpenFolder(dir) => platform::open_folder(&dir).err().map(Msg::Notice),
            Effect::Relaunch => match relaunch() {
                Ok(()) => {
                    self.win.close();
                    None
                }
                Err(e) => Some(Msg::Notice(e)),
            },
        }
    }

    pub fn shutdown(&mut self) {
        for (_, w) in self.db.drain() {
            cancel(&w.cancel);
        }
        for (_, w) in self.files.drain() {
            w.stop.store(true, Ordering::Relaxed);
            for c in w.cancels.values().chain(w.archive.iter()) {
                c.store(true, Ordering::Relaxed);
            }
        }
        // Archives copied from hosts (#258).
        if let Some(dir) = archive_dir(0).parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
        tunnel::close_all();
        telepad_core::files::rsync::wait_stopped(std::time::Duration::from_secs(3));
        if let Some(t) = self.applying.take() {
            let _ = t.join();
        }
    }

    fn with_store<T>(
        &self,
        f: impl FnOnce(&store::Store) -> Result<T, store::StoreError>,
    ) -> Result<T, String> {
        match &self.ws {
            Some(ws) => f(&ws.store).map_err(|e| e.to_string()),
            None => Err("no database".into()),
        }
    }

    /// Run `job` on a thread and send its answer; [`Self::spawn`] for `failed`.
    fn background(
        &self,
        failed: impl FnOnce(String) -> Msg + Send + 'static,
        job: impl FnOnce() -> Msg + Send + 'static,
    ) {
        let (tx, win) = (self.tx.clone(), self.win.clone());
        self.spawn(failed, move || {
            let _ = tx.send(job());
            win.repaint();
        });
    }

    /// Run `job`, which sends its answers itself, on a thread. When it panics,
    /// `failed` makes the answer (#315): the error for whoever waits.
    fn spawn(
        &self,
        failed: impl FnOnce(String) -> Msg + Send + 'static,
        job: impl FnOnce() + Send + 'static,
    ) {
        let (tx, win) = (self.tx.clone(), self.win.clone());
        thread::spawn(move || {
            let r: Result<(), String> = telepad_core::caught(|| {
                job();
                Ok(())
            });
            if let Err(e) = r {
                let _ = tx.send(failed(e));
                win.repaint();
            }
        });
    }
}

#[cfg(test)]
mod tests;
