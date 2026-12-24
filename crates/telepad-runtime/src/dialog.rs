//! Native file dialogs (#337). A dialog runs a message loop of its own, and
//! that loop also runs the window's tasks: opened inside [`Runtime::dispatch`],
//! while the window's state is borrowed, the next task borrows it again and
//! Telepad ends. So the runtime only prepares a [`Dialog`]; the window opens it
//! once nothing is borrowed, and the choice comes back through
//! [`Runtime::frame`].

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::mpsc::Sender;

use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use rfd::AsyncFileDialog;
use telepad_app::Msg;

use crate::{Runtime, Window};

/// What the user is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pick {
    File,
    Folder,
    /// A file to write.
    Save,
}

/// What follows the choice (`None`: cancelled). It runs on the window's thread
/// and must not wait: reading and writing belong in [`Runtime::background`].
pub(crate) type Then = Box<dyn FnOnce(&mut Runtime, Option<PathBuf>) -> Option<Msg>>;

/// The way back to the runtime. Dropped without a choice (the window is gone,
/// the dialog failed), it says cancelled, so nobody waits for ever.
struct Answer {
    tx: Sender<Option<PathBuf>>,
    win: Arc<dyn Window>,
    sent: bool,
}

impl Answer {
    fn send(mut self, path: Option<PathBuf>) {
        self.give(path);
    }

    fn give(&mut self, path: Option<PathBuf>) {
        if !std::mem::replace(&mut self.sent, true) {
            let _ = self.tx.send(path);
            self.win.repaint();
        }
    }
}

impl Drop for Answer {
    fn drop(&mut self) {
        self.give(None);
    }
}

/// A file dialog ready to be opened by the window ([`Window::open_dialog`]).
pub struct Dialog {
    pick: Pick,
    ask: AsyncFileDialog,
    answer: Answer,
}

impl Dialog {
    /// Keep the dialog in front of `window`, which takes no input meanwhile.
    pub fn over(mut self, window: &(impl HasWindowHandle + HasDisplayHandle)) -> Self {
        self.ask = self.ask.set_parent(window);
        self
    }

    /// Open it. Call this on the window's thread (macOS wants that) while
    /// nothing of the window is borrowed; the future may be awaited anywhere.
    pub fn open(self) -> impl Future<Output = ()> + Send + 'static {
        type Picked = Pin<Box<dyn Future<Output = Option<rfd::FileHandle>> + Send>>;
        let Self { pick, ask, answer } = self;
        let picked: Picked = match pick {
            Pick::File => Box::pin(ask.pick_file()),
            Pick::Folder => Box::pin(ask.pick_folder()),
            Pick::Save => Box::pin(ask.save_file()),
        };
        async move { answer.send(picked.await.map(|f| f.path().to_path_buf())) }
    }

    /// The user's choice, without a dialog.
    #[cfg(test)]
    pub(crate) fn choose(self, path: Option<PathBuf>) {
        self.answer.send(path);
    }
}

impl Runtime {
    /// Ask for a file or folder; `then` gets the choice in a later frame. Only
    /// one dialog at a time: a second one is cancelled at once.
    pub(crate) fn pick(
        &mut self,
        pick: Pick,
        ask: AsyncFileDialog,
        then: impl FnOnce(&mut Runtime, Option<PathBuf>) -> Option<Msg> + 'static,
    ) -> Option<Msg> {
        if self.picking.is_some() {
            let _ = self
                .tx
                .send(Msg::Notice("Another file dialog is still open".into()));
            self.win.repaint();
            return then(self, None);
        }
        self.picking = Some(Box::new(then));
        self.win.open_dialog(Dialog {
            pick,
            ask,
            answer: Answer {
                tx: self.picked.0.clone(),
                win: self.win.clone(),
                sent: false,
            },
        });
        None
    }

    /// The choice of the open dialog, if it was made: whether there was one,
    /// and the message that follows it.
    pub(crate) fn take_pick(&mut self) -> (bool, Option<Msg>) {
        let Ok(path) = self.picked.1.try_recv() else {
            return (false, None);
        };
        let msg = self.picking.take().and_then(|then| then(self, path));
        (true, msg)
    }
}
