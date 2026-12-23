//! Changes of this computer from My Computer (#332).

use telepad_app::local::{LcEffect, LcMsg};
use telepad_core::programs::{NoUninstall, RunError};

use super::*;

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
                        let result = telepad_core::local::uninstall_command(&key);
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
                        let result = telepad_core::local::uninstall(&command);
                        Msg::Local(LcMsg::Ended { key, result })
                    },
                );
                None
            }
            LcEffect::ReadApps => {
                self.background(
                    |e| Msg::Local(LcMsg::Apps(Err(e))),
                    || Msg::Local(LcMsg::Apps(telepad_core::local::read_apps())),
                );
                None
            }
            LcEffect::Log(entry) => self.history_send(HistCmd::Add(entry)),
        }
    }
}
