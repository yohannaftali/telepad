//! Turning a Windows feature on or off (#333): asked first, one at a time,
//! read again afterwards.

use std::time::Instant;

use telepad_domain::features::{
    ChangeError, Changed, Feature, FeatureChange, FeatureState, changed,
};
use telepad_domain::history::{self, Outcome};
use telepad_domain::programs::RunError;

use super::LcEffect;
use crate::state::Model;

#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub feature: Feature,
    pub change: FeatureChange,
}

impl Change {
    fn title(&self) -> String {
        let to = if self.change.on { "on" } else { "off" };
        format!("Turn {to} {}", self.feature.title)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub ok: bool,
    pub text: String,
}

#[derive(Debug, Default)]
pub struct FeatureWork {
    /// Shown to the user, not started yet.
    pub ask: Option<Change>,
    /// Runs, or its result is being read.
    pub running: Option<Change>,
    ended: Option<Result<Changed, ChangeError>>,
    before: Vec<Feature>,
    /// How the last change ended.
    pub note: Option<Note>,
    /// Windows has to start again to finish a change.
    pub restart: bool,
    /// When the features were last read on their own.
    pub read: Option<Instant>,
}

#[derive(Debug, Clone)]
pub enum FtMsg {
    /// The box of the feature with this technical name.
    Toggle(String),
    Answer(bool),
    Ended(Result<Changed, ChangeError>),
    Read(Result<Vec<Feature>, String>),
    /// Windows' own dialog.
    OpenDialog,
    DialogClosed(Result<(), RunError>),
}

#[derive(Debug, Clone)]
pub enum FtEffect {
    /// As administrator, on a thread → [`FtMsg::Ended`].
    Change(FeatureChange),
    /// → [`FtMsg::Read`].
    Read,
    /// → [`FtMsg::DialogClosed`].
    OpenDialog,
}

fn log(c: &Change, outcome: Outcome, error: String) -> LcEffect {
    LcEffect::Log(Box::new(history::Entry {
        kind: history::Kind::Computer,
        host: telepad_domain::config::LOCAL_ALIAS.into(),
        title: c.title(),
        detail: c.change.to_string(),
        outcome,
        error,
        ..Default::default()
    }))
}

/// Compares the features before and after a change.
fn result(c: &Change, end: Changed, before: &[Feature], now: &[Feature]) -> Note {
    let name = &c.change.name;
    let title = &c.feature.title;
    let state = now.iter().find(|f| f.name == *name).map(|f| f.state);
    let is_on = state == Some(FeatureState::On);
    let as_asked = state.is_some_and(|s| s != FeatureState::Unknown) && is_on == c.change.on;
    let mut text = match (end, as_asked) {
        (Changed::Restart, _) => format!("{title} changes when Windows is restarted"),
        (Changed::Done, true) => format!("{title} is {}", if is_on { "on" } else { "off" }),
        (Changed::Done, false) => {
            let state = state.map_or("no longer listed", FeatureState::label);
            format!("dism reported no error, but {title} is: {state}")
        }
    };
    let others: Vec<String> = changed(before, now)
        .into_iter()
        .filter(|f| f.name != *name)
        .map(|f| format!("{} ({})", f.title, f.state.label()))
        .collect();
    if !others.is_empty() {
        text += &format!(". Also changed: {}", others.join(", "));
    }
    Note {
        ok: as_asked || end == Changed::Restart,
        text,
    }
}

pub(super) fn update(
    m: &mut Model,
    msg: FtMsg,
    now: Instant,
    say: &mut dyn FnMut(&mut Model, String),
) -> Vec<LcEffect> {
    let mut fx = Vec::new();
    let read = || LcEffect::Feature(FtEffect::Read);
    let w = &mut m.local_work.features;
    match msg {
        FtMsg::Toggle(name) => {
            let all = m.local.report.as_ref().and_then(|r| r.features.as_ref());
            let feature = all.and_then(|a| a.iter().find(|f| f.name.as_str() == name));
            if let Some(f) = feature
                && f.state != FeatureState::Unknown
                && w.running.is_none()
                && w.ask.is_none()
            {
                w.ask = Some(Change {
                    feature: f.clone(),
                    change: FeatureChange {
                        name: f.name.clone(),
                        on: f.state != FeatureState::On,
                    },
                });
            }
        }
        FtMsg::Answer(yes) => {
            if let Some(c) = w.ask.take().filter(|_| yes) {
                fx.push(LcEffect::Feature(FtEffect::Change(c.change.clone())));
                w.note = None;
                let report = m.local.report.as_ref();
                w.before = report.and_then(|r| r.features.clone()).unwrap_or_default();
                w.running = Some(c);
            }
        }
        // The features say what really changed, also after a failure.
        FtMsg::Ended(end) if w.running.is_some() => {
            w.ended = Some(end);
            fx.push(read());
        }
        FtMsg::Ended(_) => {}
        FtMsg::Read(got) => {
            let done = w
                .ended
                .take()
                .and_then(|end| Some((w.running.take()?, end)));
            if let Some((c, end)) = done {
                w.restart |= end == Ok(Changed::Restart);
                let note = match (&end, &got) {
                    (Ok(end), Ok(now)) => result(&c, *end, &w.before, now),
                    (Ok(_), Err(e)) => Note {
                        ok: false,
                        text: format!("{}: done, but not checked: {e}", c.title()),
                    },
                    (Err(e), _) => Note {
                        ok: false,
                        text: format!("{} did not work: {e}", c.title()),
                    },
                };
                let outcome = match &end {
                    Err(ChangeError::Run(RunError::Refused)) => Outcome::Cancelled,
                    _ if note.ok => Outcome::Done,
                    _ => Outcome::Failed,
                };
                let error = if note.ok {
                    String::new()
                } else {
                    note.text.clone()
                };
                fx.push(log(&c, outcome, error));
                w.note = Some(note);
            }
            if let (Ok(got), Some(r)) = (got, &mut m.local.report) {
                w.read = Some(now);
                r.features = Some(got);
                r.features_error = None;
            }
        }
        FtMsg::OpenDialog => fx.push(LcEffect::Feature(FtEffect::OpenDialog)),
        // A running change is read at its own end.
        FtMsg::DialogClosed(Ok(())) if w.running.is_some() => {}
        FtMsg::DialogClosed(Ok(())) => fx.push(read()),
        FtMsg::DialogClosed(Err(e)) => say(m, format!("Windows Features did not open: {e}")),
    }
    fx
}
