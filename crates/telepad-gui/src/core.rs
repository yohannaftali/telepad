//! The model and the runtime behind the window. The only place that runs
//! `update()` and its effects; views read it and call [`Core::send`].

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui_kit::*;
use telepad_app::{Msg, State};
use telepad_runtime::Runtime;

use crate::Args;

/// Least time between two frames for background results.
const FRAME_GAP: Duration = Duration::from_millis(100);

/// What background threads ask of the window.
enum Ask {
    Frame,
    Copy(String),
    Dialog(Box<telepad_runtime::Dialog>),
    Close,
}

/// The GPUI window as the runtime sees it. Its calls come from any thread, so
/// they only leave a note for the window's own thread.
struct GpuiWindow {
    asks: async_channel::Sender<Ask>,
    /// A frame is already asked for.
    waiting: Arc<AtomicBool>,
    focused: Arc<AtomicBool>,
}

impl telepad_runtime::Window for GpuiWindow {
    fn repaint(&self) {
        if !self.waiting.swap(true, Ordering::AcqRel) {
            let _ = self.asks.try_send(Ask::Frame);
        }
    }

    fn focused(&self) -> bool {
        self.focused.load(Ordering::Relaxed)
    }

    fn copy_text(&self, text: String) {
        let _ = self.asks.try_send(Ask::Copy(text));
    }

    fn open_dialog(&self, dialog: telepad_runtime::Dialog) {
        let _ = self.asks.try_send(Ask::Dialog(Box::new(dialog)));
    }

    fn close(&self) {
        let _ = self.asks.try_send(Ask::Close);
    }

    /// Text first, then what it lacks: arrows and symbols, icons.
    fn pdf_fonts(&self) -> Vec<Arc<[u8]>> {
        use crate::assets::{HACK, PHOSPHOR, UBUNTU};
        [UBUNTU, HACK, PHOSPHOR].map(Arc::from).to_vec()
    }
}

/// A second passed (#296): ages ("12s ago") and timers on screen move. The
/// views that show them observe it; a second alone draws nothing else again.
pub struct Clock;

impl Global for Clock {}

pub struct Core {
    pub state: State,
    /// The right-click menu on screen.
    pub menu: Option<crate::menu::Open>,
    /// `None` in tests: `update()` runs, its effects are kept in `effects`.
    runtime: Option<Runtime>,
    #[cfg(test)]
    pub effects: Vec<telepad_app::Effect>,
    focused: Arc<AtomicBool>,
}

impl Core {
    /// `handle`: the window shown, which file dialogs belong to.
    pub fn start(args: &Args, handle: AnyWindowHandle, cx: &mut App) -> Entity<Self> {
        let (asks, asked) = async_channel::unbounded();
        let waiting = Arc::new(AtomicBool::new(false));
        let focused = Arc::new(AtomicBool::new(false));
        let window = Arc::new(GpuiWindow {
            asks,
            waiting: waiting.clone(),
            focused: focused.clone(),
        });
        let mut state = State::default();
        let runtime = Runtime::start(
            window,
            &mut state,
            args.config.as_deref(),
            args.db.as_deref(),
            args.prefs.as_deref(),
            args.history.as_deref(),
            args.update_db.as_deref(),
        );
        cx.new(|cx: &mut Context<Self>| {
            // Results of background work. After one is drawn, the next waits
            // a little: what arrives meanwhile is drawn in one frame (#296),
            // so a hundred hosts answering do not draw a hundred frames.
            cx.spawn(async move |this, cx| {
                while let Ok(ask) = asked.recv().await {
                    // Opened here, where the app is not borrowed (#337): the
                    // dialog's own message loop may run any task of the app.
                    // Without the window the dialog is dropped: cancelled.
                    let ask = match ask {
                        Ask::Dialog(dialog) => {
                            if let Ok(dialog) = handle.update(cx, |_, w, _| dialog.over(w)) {
                                let answered = dialog.open();
                                cx.background_executor().spawn(answered).detach();
                            }
                            continue;
                        }
                        ask => ask,
                    };
                    let frame = matches!(ask, Ask::Frame);
                    let ok = this.update(cx, |core, cx| match ask {
                        Ask::Frame => {
                            // Cleared first: a result that arrives now asks again.
                            waiting.store(false, Ordering::Release);
                            core.frame(cx);
                        }
                        Ask::Copy(text) => cx.write_to_clipboard(ClipboardItem::new_string(text)),
                        Ask::Close => cx.quit(),
                        Ask::Dialog(_) => {}
                    });
                    if ok.is_err() {
                        break;
                    }
                    if frame {
                        cx.background_executor().timer(FRAME_GAP).await;
                    }
                }
            })
            .detach();
            // Ages ("12s ago") and timers move without input; the model is
            // drawn again only if the tick changed it.
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    let ticked = this.update(cx, |core, cx| {
                        if core.tick() {
                            cx.notify();
                        }
                        cx.set_global(Clock);
                    });
                    if ticked.is_err() {
                        break;
                    }
                }
            })
            .detach();
            cx.on_app_quit(|core: &mut Self, _| {
                core.quit();
                async {}
            })
            .detach();
            Self {
                state,
                menu: None,
                runtime: Some(runtime),
                #[cfg(test)]
                effects: Vec::new(),
                focused,
            }
        })
    }

    /// `update()` runs, its effects do not.
    #[cfg(test)]
    pub fn without_runtime(state: State) -> Self {
        Self {
            state,
            menu: None,
            runtime: None,
            #[cfg(test)]
            effects: Vec::new(),
            focused: Arc::default(),
        }
    }

    /// Run a message through `update()` and its effects, then redraw.
    pub fn send(&mut self, msg: Msg, cx: &mut Context<Self>) {
        match &mut self.runtime {
            Some(rt) => rt.dispatch(&mut self.state, msg),
            None => {
                let _fx = telepad_app::update(&mut self.state, msg, std::time::Instant::now());
                #[cfg(test)]
                self.effects.extend(_fx);
            }
        }
        cx.notify();
    }

    pub fn set_focused(&self, on: bool) {
        self.focused.store(on, Ordering::Relaxed);
    }

    fn frame(&mut self, cx: &mut Context<Self>) {
        self.tick();
        cx.notify();
    }

    /// Results and the tick into the model; whether it may have changed.
    fn tick(&mut self) -> bool {
        match &mut self.runtime {
            Some(rt) => rt.frame(&mut self.state),
            None => false,
        }
    }

    fn quit(&mut self) {
        if let Some(rt) = &mut self.runtime {
            rt.flush_prefs(&self.state.model);
            rt.flush_history();
            rt.flush_strategy();
            rt.shutdown();
        }
    }
}
