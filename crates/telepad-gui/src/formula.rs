//! Formulas of a formatted text (#328): drawn by workers
//! (`telepad_core::files::formula`), kept until their text, colour or size
//! changes. A page asks for what it shows and is drawn again when it is there.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use gpui_kit::component::ActiveTheme;
use gpui_kit::*;
use telepad_core::files::formula::{Drawn, Ink, draw};
use telepad_core::files::markup::Block;

use crate::markup::size_of;

/// Pictures kept, in bytes and in number; then all are forgotten.
const BYTES: usize = 128 << 20;
const COUNT: usize = 4_000;
/// Formulas of a text drawn before it is shown; the rest when they are seen.
const AHEAD: usize = 300;

#[derive(Clone)]
pub enum Formula {
    Drawing,
    Ready(Picture),
    /// Why it cannot be drawn.
    Failed(SharedString),
}

/// Sizes in logical pixels.
#[derive(Clone)]
pub struct Picture {
    pub image: Arc<RenderImage>,
    pub width: f32,
    pub height: f32,
    /// How far it goes below the line of the text.
    pub below: f32,
}

/// Colours and scale of the window.
#[derive(Clone, Copy, PartialEq)]
struct Pen {
    text: [u8; 3],
    head: [u8; 3],
    scale: f32,
}

#[derive(Default)]
struct Kept {
    all: HashMap<(String, Ink), Formula>,
    bytes: usize,
    pen: Option<Pen>,
    /// Forgotten pictures the window still has to let go.
    old: Vec<Arc<RenderImage>>,
}

/// Shared with the workers that draw.
#[derive(Clone, Default)]
pub struct Formulas(Arc<Mutex<Kept>>);

impl Global for Formulas {}

fn rgb(c: Hsla) -> [u8; 3] {
    let c = Rgba::from(c);
    [c.r, c.g, c.b].map(|v| (v * 255.0).round() as u8)
}

/// The formulas of a block, in the order of its text.
fn wanted(b: &Block, pen: Pen) -> Vec<(String, Ink)> {
    let ink = Ink {
        rgb: match &b.row {
            Some(r) if r.head => pen.head,
            _ => pen.text,
        },
        em: (size_of(b) * pen.scale).round() as u16,
        display: b.formula,
    };
    if b.formula {
        return vec![(b.text.clone(), ink)];
    }
    let math = b.runs.iter().filter(|(_, l)| l.math);
    math.map(|(r, _)| (b.text[r.clone()].to_string(), ink))
        .collect()
}

fn picture(d: Drawn, scale: f32) -> Formula {
    let (w, h) = (d.width, d.height);
    match crate::files::picture(w, h, &d.rgba) {
        Some(image) => Formula::Ready(Picture {
            image,
            width: w as f32 / scale,
            height: h as f32 / scale,
            below: d.below / scale,
        }),
        None => Formula::Failed("no room for the picture".into()),
    }
}

impl Formulas {
    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Draws one, on a worker.
    fn make(&self, key: (String, Ink), scale: f32) {
        let done = match draw(&key.0, key.1) {
            Ok(d) => picture(d, scale),
            Err(e) => Formula::Failed(e.into()),
        };
        let bytes = match &done {
            Formula::Ready(p) => (p.width * p.height * scale * scale * 4.0) as usize,
            _ => 0,
        };
        let mut k = self.kept();
        if k.bytes + bytes > BYTES || k.all.len() >= COUNT {
            let all = std::mem::take(&mut k.all);
            k.bytes = 0;
            for f in all.into_values() {
                if let Formula::Ready(p) = f {
                    k.old.push(p.image);
                }
            }
        }
        k.bytes += bytes;
        k.all.insert(key, done);
    }

    /// Draws the first formulas of a text not shown yet, so that it does not
    /// appear in two steps. For a worker.
    pub fn ahead(&self, blocks: &[Block]) {
        let Some(pen) = self.kept().pen else { return };
        let all = blocks.iter().flat_map(|b| wanted(b, pen)).take(AHEAD);
        for key in all {
            let known = self.kept().all.contains_key(&key);
            if !known {
                self.make(key, pen.scale);
            }
        }
    }
}

/// The formulas of a block as far as they are drawn; asks for the others.
pub fn of(b: &Block, window: &mut Window, cx: &mut App) -> Vec<Formula> {
    if !b.formula && !b.runs.iter().any(|(_, l)| l.math) {
        return Vec::new();
    }
    let t = cx.theme();
    let pen = Pen {
        text: rgb(t.foreground),
        head: rgb(t.table_head_foreground),
        scale: window.scale_factor(),
    };
    if !cx.has_global::<Formulas>() {
        cx.set_global(Formulas::default());
    }
    let formulas = cx.global::<Formulas>().clone();
    let (mut found, mut missing) = (Vec::new(), Vec::new());
    let old = {
        let mut k = formulas.kept();
        k.pen = Some(pen);
        for key in wanted(b, pen) {
            found.push(match k.all.get(&key) {
                Some(f) => f.clone(),
                None => {
                    k.all.insert(key.clone(), Formula::Drawing);
                    missing.push(key);
                    Formula::Drawing
                }
            });
        }
        std::mem::take(&mut k.old)
    };
    for image in old {
        let _ = window.drop_image(image);
    }
    if !missing.is_empty() {
        let view = window.current_view();
        let work = cx.background_executor().spawn(async move {
            for key in missing {
                formulas.make(key, pen.scale);
            }
        });
        cx.spawn(async move |cx| {
            work.await;
            cx.update(|cx| cx.notify(view));
        })
        .detach();
    }
    found
}

/// How many formulas are drawn and how many could not be.
#[cfg(test)]
pub fn counts(cx: &App) -> (usize, usize) {
    let Some(f) = cx.try_global::<Formulas>() else {
        return (0, 0);
    };
    let k = f.kept();
    let n = |ready: bool| {
        let same = |f: &&Formula| match f {
            Formula::Ready(_) => ready,
            Formula::Failed(_) => !ready,
            Formula::Drawing => false,
        };
        k.all.values().filter(same).count()
    };
    (n(true), n(false))
}
