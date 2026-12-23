//! What the user changes on this computer from My Computer (#332): starting
//! a program's own uninstaller. Every change is asked first and logged.

pub mod features;

use std::time::{Duration, Instant};

use telepad_domain::history::{self, Outcome};
use telepad_domain::model::App;
use telepad_domain::programs::{NoUninstall, RunError, UninstallCommand};

use crate::state::Model;

/// Many uninstallers start a copy of themselves and end at once: the list is
/// read again this often, for this long, until the program is gone.
const CHECK_EVERY: Duration = Duration::from_secs(5);
const CHECK_FOR: Duration = Duration::from_secs(300);

/// A program with the command that removes it.
#[derive(Debug, Clone, PartialEq)]
pub struct Removal {
    pub app: App,
    pub command: UninstallCommand,
}

/// An uninstaller that ended.
#[derive(Debug)]
pub struct Ended {
    pub removal: Removal,
    at: Instant,
    /// The list was read since, and the program is still in it.
    still_there: bool,
}

#[derive(Debug, Default)]
pub struct LocalWork {
    /// Its uninstall command is being read.
    pub looking: Option<App>,
    /// Shown to the user, not started yet.
    pub ask: Option<Removal>,
    /// Their uninstallers run.
    pub running: Vec<Removal>,
    /// Watched until they are gone.
    pub ended: Vec<Ended>,
    /// The list is being read, or when that was asked last.
    reading: bool,
    checked: Option<Instant>,
    /// When the programs were last read on their own: an older read of the
    /// whole computer does not bring them back.
    pub apps_read: Option<Instant>,
    /// Windows features (#333).
    pub features: features::FeatureWork,
}

impl LocalWork {
    /// Its uninstaller runs, or the list is read after it.
    pub fn removing(&self, key: &str) -> bool {
        let ended = self.ended.iter().filter(|e| !e.still_there);
        let mut all = self.running.iter().chain(ended.map(|e| &e.removal));
        all.any(|r| r.app.key == key)
    }

    fn read(&mut self, now: Instant) -> Option<LcEffect> {
        if std::mem::replace(&mut self.reading, true) {
            return None;
        }
        self.checked = Some(now);
        Some(LcEffect::ReadApps)
    }

    /// Reads the list again while a program is waited for.
    pub fn tick(&mut self, now: Instant) -> Option<LcEffect> {
        let due = |t: Instant| now.saturating_duration_since(t) >= CHECK_EVERY;
        if self.ended.is_empty() || !self.checked.is_none_or(due) {
            return None;
        }
        self.read(now)
    }
}

#[derive(Debug, Clone)]
pub enum LcMsg {
    /// "Uninstall…" of the program with this registry key.
    Uninstall(String),
    Found {
        key: String,
        result: Result<UninstallCommand, NoUninstall>,
    },
    /// The dialog: remove it, or not.
    Answer(bool),
    /// The uninstaller ended (or never started), with its exit code.
    Ended {
        key: String,
        result: Result<Option<i32>, RunError>,
    },
    Apps(Result<Vec<App>, String>),
    /// Windows features (#333).
    Feature(features::FtMsg),
}

#[derive(Debug, Clone)]
pub enum LcEffect {
    /// Read the command anew → [`LcMsg::Found`].
    Look(String),
    /// Start it and wait on a thread → [`LcMsg::Ended`].
    Uninstall {
        key: String,
        command: UninstallCommand,
    },
    /// → [`LcMsg::Apps`].
    ReadApps,
    Log(Box<history::Entry>),
    /// Windows features (#333).
    Feature(features::FtEffect),
}

fn log(r: &Removal, outcome: Outcome, error: String) -> LcEffect {
    LcEffect::Log(Box::new(history::Entry {
        kind: history::Kind::Computer,
        host: telepad_domain::config::LOCAL_ALIAS.into(),
        title: format!("Uninstall {}", r.app.title()),
        detail: r.command.to_string(),
        outcome,
        error,
        ..Default::default()
    }))
}

pub fn update(
    m: &mut Model,
    msg: LcMsg,
    now: Instant,
    say: &mut dyn FnMut(&mut Model, String),
) -> Vec<LcEffect> {
    let mut fx = Vec::new();
    match msg {
        LcMsg::Feature(f) => return features::update(m, f, now, say),
        LcMsg::Uninstall(key) => {
            let apps = m.local.report.as_ref().and_then(|r| r.apps.as_ref());
            let app = apps.and_then(|a| a.iter().find(|a| a.key == key)).cloned();
            let Some(app) = app else { return fx };
            let w = &mut m.local_work;
            if w.removing(&key) || w.ask.is_some() {
                return fx;
            }
            if let Some(why) = app.blocked {
                say(m, format!("{} cannot be uninstalled: {why}", app.name));
                return fx;
            }
            // Tried again: the first try is over.
            let again = |e: &mut Ended| e.removal.app.key == key;
            for e in w.ended.extract_if(.., again) {
                let why = "still installed when it was started again";
                fx.push(log(&e.removal, Outcome::Failed, why.into()));
            }
            w.looking = Some(app);
            fx.push(LcEffect::Look(key));
        }
        LcMsg::Found { key, result } => {
            let w = &mut m.local_work;
            let Some(app) = w.looking.take_if(|a| a.key == key) else {
                return fx;
            };
            match result {
                Ok(command) => w.ask = Some(Removal { app, command }),
                Err(why) => {
                    say(m, format!("{} cannot be uninstalled: {why}", app.name));
                    if why == NoUninstall::Gone {
                        fx.extend(m.local_work.read(now));
                    }
                }
            }
        }
        LcMsg::Answer(yes) => {
            let w = &mut m.local_work;
            if let Some(r) = w.ask.take().filter(|_| yes) {
                fx.push(LcEffect::Uninstall {
                    key: r.app.key.clone(),
                    command: r.command.clone(),
                });
                w.running.push(r);
            }
        }
        LcMsg::Ended { key, result } => {
            let w = &mut m.local_work;
            let Some(n) = w.running.iter().position(|r| r.app.key == key) else {
                return fx;
            };
            let r = w.running.remove(n);
            match result {
                Ok(_) => {
                    w.ended.push(Ended {
                        removal: r,
                        at: now,
                        still_there: false,
                    });
                    fx.extend(w.read(now));
                }
                Err(e) => {
                    say(
                        m,
                        format!("The uninstaller of {} did not start: {e}", r.app.name),
                    );
                    let outcome = match e {
                        RunError::Refused => Outcome::Cancelled,
                        _ => Outcome::Failed,
                    };
                    fx.push(log(&r, outcome, e.to_string()));
                }
            }
        }
        LcMsg::Apps(result) => {
            let w = &mut m.local_work;
            w.reading = false;
            let mut said = None;
            for mut e in std::mem::take(&mut w.ended) {
                let (key, name) = (&e.removal.app.key, &e.removal.app.name);
                let gone = matches!(&result, Ok(apps) if apps.iter().all(|a| a.key != *key));
                if gone {
                    said = Some(format!("{name} was removed"));
                    fx.push(log(&e.removal, Outcome::Done, String::new()));
                } else if now.saturating_duration_since(e.at) >= CHECK_FOR {
                    let why = match &result {
                        Ok(_) => "still installed 5 minutes after its uninstaller ended".into(),
                        Err(why) => format!("not known whether it was removed: {why}"),
                    };
                    fx.push(log(&e.removal, Outcome::Failed, why));
                } else {
                    if !e.still_there {
                        said = Some(format!(
                            "{name} is still installed; Telepad looks again for 5 minutes"
                        ));
                    }
                    e.still_there = true;
                    w.ended.push(e);
                }
            }
            if let Ok(apps) = result {
                w.apps_read = Some(now);
                if let Some(r) = &mut m.local.report {
                    r.apps = Some(apps);
                }
            }
            if let Some(t) = said {
                say(m, t);
            }
        }
    }
    fx
}
