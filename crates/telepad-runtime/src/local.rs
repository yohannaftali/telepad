//! Changes of this computer from My Computer (#332, #333).

use telepad_app::local::features::{FtEffect, FtMsg};
use telepad_app::local::{LcEffect, LcMsg};
use telepad_core::features::ChangeError;
use telepad_core::local;
use telepad_core::programs::{NoUninstall, RunError};

use super::*;

fn feature(m: FtMsg) -> Msg {
    Msg::Local(LcMsg::Feature(m))
}

impl Runtime {
    pub(super) fn run_local(&mut self, e: LcEffect) -> Option<Msg> {
        match e {
            LcEffect::Look(key) => {
                let k = key.clone();
                self.background(
                    move |_| {
                        let result = Err(NoUninstall::Unreadable);
                        Msg::Local(LcMsg::Found { key: k, result })
                    },
                    move || {
                        let result = local::uninstall_command(&key);
                        Msg::Local(LcMsg::Found { key, result })
                    },
                );
                None
            }
            LcEffect::Uninstall { key, command } => {
                let k = key.clone();
                self.background(
                    move |e| {
                        let result = Err(RunError::Other(e));
                        Msg::Local(LcMsg::Ended { key: k, result })
                    },
                    move || {
                        let result = local::uninstall(&command);
                        Msg::Local(LcMsg::Ended { key, result })
                    },
                );
                None
            }
            LcEffect::ReadApps => {
                self.background(
                    |e| Msg::Local(LcMsg::Apps(Err(e))),
                    || Msg::Local(LcMsg::Apps(local::read_apps())),
                );
                None
            }
            LcEffect::Feature(FtEffect::Change(c)) => {
                let failed = |e| Err(ChangeError::Run(RunError::Other(e)));
                self.background(
                    move |e| feature(FtMsg::Ended(failed(e))),
                    move || feature(FtMsg::Ended(local::change_feature(&c))),
                );
                None
            }
            LcEffect::Feature(FtEffect::Read) => {
                self.background(
                    |e| feature(FtMsg::Read(Err(e))),
                    || feature(FtMsg::Read(local::read_features())),
                );
                None
            }
            LcEffect::Feature(FtEffect::OpenDialog) => {
                self.background(
                    |e| feature(FtMsg::DialogClosed(Err(RunError::Other(e)))),
                    || feature(FtMsg::DialogClosed(local::windows_features_dialog())),
                );
                None
            }
            LcEffect::Log(entry) => self.history_send(HistCmd::Add(entry)),
        }
    }
}
