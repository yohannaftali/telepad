//! The time pages show (#296). A page that reads it is drawn again every
//! second, for its ages ("12s ago") and timers; any other page only when the
//! model changes.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::*;

thread_local! {
    /// The page being built: it learns that it reads the time.
    static READER: RefCell<Option<Rc<Cell<bool>>>> = const { RefCell::new(None) };
}

/// Now, for something shown.
pub fn now() -> Instant {
    READER.with(|r| {
        if let Some(f) = &*r.borrow() {
            f.set(true);
        }
    });
    Instant::now()
}

/// How long ago `t` was, for something shown.
pub fn since(t: Instant) -> Duration {
    now().saturating_duration_since(t)
}

/// "12s", "5m", "3h 10m", "4d 2h": every age and duration on screen.
pub fn short(d: Duration) -> String {
    let s = d.as_secs();
    match s {
        0..60 => format!("{s}s"),
        60..3600 => format!("{}m", s / 60),
        3600..172_800 => format!("{}h {}m", s / 3600, s % 3600 / 60),
        _ => format!("{}d {}h", s / 86400, s % 86400 / 3600),
    }
}

/// Runs `f` with `flag` as the page being built.
pub fn reading<R>(flag: &Rc<Cell<bool>>, f: impl FnOnce() -> R) -> R {
    let before = READER.with(|r| r.replace(Some(flag.clone())));
    let out = f();
    READER.with(|r| *r.borrow_mut() = before);
    out
}

/// A page's element: what it builds later (tables, lists) also tells `flag`.
pub struct Watch {
    pub flag: Rc<Cell<bool>>,
    pub inner: AnyElement,
    /// For `TELEPAD_PERF`: whose time this is.
    pub win: telepad_app::workspace::Win,
}

impl Watch {
    fn step<R>(&mut self, f: impl FnOnce(&mut AnyElement) -> R) -> R {
        let start = Instant::now();
        let out = reading(&self.flag, || f(&mut self.inner));
        crate::perf::page_time(self.win, start.elapsed());
        out
    }
}

impl Element for Watch {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let id = self.step(|e| e.request_layout(window, cx));
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.step(|e| e.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.step(|e| e.paint(window, cx));
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::short;

    #[test]
    fn ages_are_short() {
        let t = |s| short(Duration::from_secs(s));
        assert_eq!(t(0), "0s");
        assert_eq!(t(59), "59s");
        assert_eq!(t(3599), "59m");
        assert_eq!(t(11_400), "3h 10m");
        assert_eq!(t(172_800), "2d 0h");
    }
}
