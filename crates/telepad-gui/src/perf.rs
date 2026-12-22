//! `TELEPAD_PERF=1` (#296): once a second, on stderr, how many frames were
//! drawn, how long they took and which pages were built again; `2`: every
//! frame. Costs nothing when it is off.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use telepad_app::workspace::Win;

fn level() -> u8 {
    static LEVEL: OnceLock<u8> = OnceLock::new();
    *LEVEL.get_or_init(|| {
        std::env::var("TELEPAD_PERF")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0)
    })
}

fn on() -> bool {
    level() > 0
}

#[derive(Default)]
struct Stats {
    since: Option<Instant>,
    frame: Option<Instant>,
    frames: u32,
    total: Duration,
    longest: Duration,
    pages: BTreeMap<String, u32>,
    /// Time spent building each page.
    times: BTreeMap<String, Duration>,
}

thread_local! {
    static STATS: RefCell<Stats> = RefCell::default();
    #[cfg(test)]
    static COUNT: RefCell<BTreeMap<String, u32>> = RefCell::default();
}

/// A page was built again.
pub fn page_drawn(win: Win) {
    #[cfg(test)]
    COUNT.with(|c| *c.borrow_mut().entry(format!("{win:?}")).or_default() += 1);
    if on() {
        if level() >= 2 {
            eprintln!("telepad frame: built {win:?}");
        }
        STATS.with(|s| *s.borrow_mut().pages.entry(format!("{win:?}")).or_default() += 1);
    }
}

/// Time spent on a page's build, layout or paint.
pub fn page_time(win: Win, took: Duration) {
    if on() {
        STATS.with(|s| *s.borrow_mut().times.entry(format!("{win:?}")).or_default() += took);
    }
}

/// Pages built since the last call (tests).
#[cfg(test)]
pub fn take_pages() -> BTreeMap<String, u32> {
    COUNT.with(|c| std::mem::take(&mut *c.borrow_mut()))
}

/// A frame starts: the window's root is built.
pub fn frame_start() {
    if on() {
        STATS.with(|s| s.borrow_mut().frame = Some(Instant::now()));
    }
}

/// The frame was painted.
pub fn frame_end() {
    if !on() {
        return;
    }
    STATS.with(|s| {
        let mut s = s.borrow_mut();
        let now = Instant::now();
        if let Some(t) = s.frame.take() {
            let took = now - t;
            if level() >= 2 {
                eprintln!("telepad frame: {:.1} ms", took.as_secs_f64() * 1000.0);
            }
            s.frames += 1;
            s.total += took;
            s.longest = s.longest.max(took);
        }
        let since = *s.since.get_or_insert(now);
        if now - since >= Duration::from_secs(1) {
            let avg = s.total.as_secs_f64() * 1000.0 / f64::from(s.frames.max(1));
            let pages: Vec<String> = s
                .pages
                .iter()
                .map(|(k, v)| {
                    let ms = s.times.get(k).map_or(0.0, |d| d.as_secs_f64() * 1000.0);
                    format!("{k} {v} ({ms:.1} ms)")
                })
                .collect();
            eprintln!(
                "telepad perf: {} frame(s), {avg:.1} ms on average, {:.1} ms longest; pages built: {}",
                s.frames,
                s.longest.as_secs_f64() * 1000.0,
                if pages.is_empty() { "none".into() } else { pages.join(", ") }
            );
            *s = Stats {
                since: Some(now),
                ..Stats::default()
            };
        }
    });
}
