//! The panel below the panes of a file window: transfers (#256), history
//! (#100), shelf (#251), search (#253) and disk use (#259).

use std::time::{Duration, Instant};

use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::Input;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Disableable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_app::Drafts;
use telepad_app::files::{
    FileDraft, FileSession, FmMsg, Mode, Side, Status, TState, Transfer, history_shown,
    pause_blocked, relocate_blocked, retry_blocked,
};
use telepad_core::db::human_size;
use telepad_core::files::search::MAX_HITS;
use telepad_core::files::time_text;
use telepad_core::files::transfer::Direction;
use telepad_core::history::{Entry as HistEntry, Kind as HistKind, Outcome, format_utc};

use crate::files::{Fm, fm, progress, where_text};
use crate::icons::{self, icon, label};
use crate::menu::Item;
use crate::table::{Col, Kind, Table};
use crate::theme::{Ink, pal};
use crate::turn::Spinner;
use crate::ui::{Act, Fold, P, tool, wrap};

const ROW_H: f32 = 25.0;

fn on(d: &mut Drafts, id: u64, f: impl FnOnce(&mut FileDraft)) {
    if let Some(d) = d.files.get_mut(&id) {
        f(d);
    }
}

pub fn panel(p: &P<'_>, f: &Fm, s: &FileSession, d: &FileDraft) -> Div {
    let id = s.id;
    let page = div().size_full().flex().flex_col().gap_1();
    let page = page.child(bar(p, s, d));
    if d.show_shelf {
        page.children(shelf(p, s))
    } else if d.show_search {
        page.children(search(p, f, s))
    } else if d.show_usage {
        page.children(usage(p, s))
    } else if d.show_history {
        page.children(history(p, s, d))
    } else {
        page.child(
            div()
                .id(("transfers", id as usize))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_1()
                .children(transfers(p, s)),
        )
    }
}

fn bar(p: &P<'_>, s: &FileSession, d: &FileDraft) -> Div {
    let id = s.id;
    let ready = s.status == Status::Ready;
    let copy = |glyph, text: &'static str, tip: &'static str, from: Side| {
        let names: Vec<String> = d.selected(from).iter().cloned().collect();
        p.button(text, glyph, text)
            .small()
            .tooltip(tip)
            .disabled(!ready || names.is_empty())
            .on_click(p.send(fm(FmMsg::Copy { id, from, names })))
    };
    let (up, up_tip, down, down_tip) = if s.host.is_local() {
        (
            "Copy to right",
            "Copy the selected files of the left folder into the right one (F5, or drag them)",
            "Copy to left",
            "Copy the selected files of the right folder into the left one (F5, or drag them)",
        )
    } else {
        (
            "Upload",
            "Copy the selected local files to the host folder (F5, or drag them)",
            "Download",
            "Copy the selected host files to the local folder (F5, or drag them)",
        )
    };
    let first = !d.show_history && !d.show_shelf && !d.show_search && !d.show_usage;
    let own = |glyph, text: String, shown: bool, tip: &'static str, set: fn(&mut FileDraft)| {
        p.tab(glyph, text, shown)
            .tooltip(move |w, cx| Tooltip::new(tip).build(w, cx))
            .on_click(p.edit(move |d, _: &ClickEvent| {
                on(d, id, |d| {
                    d.show_history = false;
                    d.show_shelf = false;
                    d.show_search = false;
                    d.show_usage = false;
                    set(d);
                });
            }))
    };
    let side = d.active.unwrap_or(Side::Local);
    let hits = s.search.as_ref().map_or(0, |v| v.hits.len());
    wrap()
        .gap_1()
        .child(copy(icons::ARROW_RIGHT, up, up_tip, Side::Local))
        .child(copy(icons::ARROW_LEFT, down, down_tip, Side::Remote))
        .child(own(
            icons::SYNC,
            "Transfers".into(),
            first,
            "Copies running, waiting and done",
            |_| {},
        ))
        .child(own(
            icons::CLOCK,
            format!("History ({})", s.history.len()),
            d.show_history,
            "Every transfer and file operation on this host, also from earlier sessions",
            |d| d.show_history = true,
        ))
        .child(own(
            icons::FOLDERS,
            format!("Shelf ({})", p.m.file_shelf.len()),
            d.show_shelf,
            "Files and folders collected from several folders and computers (Ctrl+Shift+A)",
            |d| d.show_shelf = true,
        ))
        .child(
            p.tab(icons::SEARCH, format!("Search ({hits})"), d.show_search)
                .on_click(p.send(fm(FmMsg::SearchShow { id, side }))),
        )
        .child(
            p.tab(icons::DISKS, "Disk use", d.show_usage)
                .on_click(p.send(fm(FmMsg::UsageShow { id, side }))),
        )
        .when(
            first && s.transfers.iter().any(|t| t.state.finished()),
            |b| {
                b.child(
                    p.button("clear-done", icons::ERASER, "Clear finished")
                        .small()
                        .on_click(p.send(fm(FmMsg::ClearFinished(id)))),
                )
            },
        )
}

// ---------------------------------------------------------------- transfers

/// `1:05`, `2:03:10`.
fn clock(d: Duration) -> String {
    let s = d.as_secs();
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

fn transfers(p: &P<'_>, s: &FileSession) -> Vec<AnyElement> {
    if s.transfers.is_empty() {
        return vec![
            p.note(if s.host.is_local() {
                "Select files and click Copy to right / Copy to left, press F5, or drag them to \
                 the other side."
            } else {
                "Select files and click Upload / Download, press F5, or drag them to the other \
                 side."
            })
            .into_any_element(),
        ];
    }
    let now = crate::clock::now();
    let mut v: Vec<AnyElement> = total(p, s, now).into_iter().collect();
    v.extend(
        s.transfers
            .iter()
            .rev()
            .map(|t| transfer(p, s, t, now).into_any_element()),
    );
    v
}

/// All transfers of the window together (#256): bytes, time left, Pause all.
fn total(p: &P<'_>, s: &FileSession, now: Instant) -> Option<AnyElement> {
    let id = s.id;
    let on: Vec<_> = (s.transfers.iter())
        .filter(|t| matches!(t.state, TState::Running | TState::Queued))
        .collect();
    let any = |paused: bool| {
        on.iter().any(|t| {
            t.state == TState::Running && pause_blocked(s, t).is_none() && t.paused == paused
        })
    };
    let (running, paused) = (any(false), any(true));
    if on.len() < 2 && !running && !paused {
        return None;
    }
    let mut row = wrap();
    if on.len() > 1 {
        let done: u64 = on.iter().map(|t| t.bytes_done.min(t.bytes_total)).sum();
        let all: u64 = on.iter().map(|t| t.bytes_total).sum();
        let speed: f64 = (on.iter())
            .filter(|t| t.state == TState::Running && !t.paused)
            .filter_map(|t| t.speed(now))
            .sum();
        let left = if speed > 1.0 {
            let d = Duration::from_secs_f64((all - done) as f64 / speed);
            format!(" · {} left", clock(d))
        } else {
            String::new()
        };
        let text = format!(
            "{} transfers: {} of {}{left}",
            on.len(),
            human_size(done),
            human_size(all)
        );
        let part = done as f32 / all.max(1) as f32;
        row = row.child(div().w(px(420.)).child(progress(p, part, text)));
    }
    let all = |on: bool| p.send(fm(FmMsg::PauseAll { id, on }));
    Some(
        row.when(running, |r| {
            r.child(
                p.button("pause-all", icons::PAUSE, "Pause all")
                    .small()
                    .on_click(all(true)),
            )
        })
        .when(paused, |r| {
            r.child(
                p.button("resume-all", icons::PLAY, "Resume all")
                    .small()
                    .on_click(all(false)),
            )
        })
        .into_any_element(),
    )
}

fn transfer(p: &P<'_>, s: &FileSession, t: &Transfer, now: Instant) -> Div {
    let (id, transfer) = (s.id, t.id);
    let n = t.id as usize;
    let c = pal(p.cx);
    let glyph = match t.direction {
        Direction::Upload => icons::ARROW_RIGHT,
        Direction::Download => icons::ARROW_LEFT,
    };
    let (state, color) = match &t.state {
        TState::Planning => ("listing…".to_string(), None),
        TState::Asking => ("waiting for your answer".into(), None),
        TState::Previewed(_) => ("dry run done".into(), None),
        TState::Queued => ("waiting for the large copy before it".into(), None),
        TState::Running if t.paused => ("paused".into(), None),
        TState::Running => (String::new(), None),
        TState::Done {
            copied,
            skipped,
            failed,
        } => {
            let mv = t.between.as_ref().is_some_and(|b| b.job.mv);
            let did = if mv { "moved" } else { "copied" };
            let text = format!("done: {copied} {did}, {skipped} skipped, {failed} failed");
            (text, Some(if *failed > 0 { c.danger } else { c.success }))
        }
        TState::Failed(e) => (format!("failed: {e}"), Some(c.danger)),
        TState::Cancelled => ("cancelled".into(), None),
    };
    let small = |key: &'static str, glyph, text: &str| p.button((key, n), glyph, text).small();
    let dest: SharedString = t.dest.clone().into();
    let mut row = wrap()
        .child(
            label(glyph, t.title.clone())
                .id(("transfer", n))
                .tooltip(move |w, cx| Tooltip::new(dest.clone()).build(w, cx)),
        )
        .when(t.rsync, |r| r.child(p.note("rsync").text_size(px(12.))))
        .child(match color {
            Some(c) => p.color(c, state),
            None => div().child(state),
        });
    if !t.state.finished() {
        row = row.child(
            small("stop", icons::STOP, "Cancel")
                .on_click(p.send(fm(FmMsg::Cancel { id, transfer }))),
        );
    }
    if t.state == TState::Running {
        let (glyph, text, on) = if t.paused {
            (icons::PLAY, "Resume", false)
        } else {
            (icons::PAUSE, "Pause", true)
        };
        let why = pause_blocked(s, t);
        row = row.child(
            small("pause", glyph, text)
                .disabled(why.is_some())
                .when_some(why, |b, w| b.tooltip(w))
                .on_click(p.send(fm(FmMsg::Pause { id, transfer, on }))),
        );
    }
    if t.state == TState::Queued {
        for (key, glyph, text, up) in [
            ("sooner", icons::CARET_UP, "Sooner", true),
            ("later", icons::CARET_DOWN, "Later", false),
        ] {
            row = row.child(
                small(key, glyph, text)
                    .tooltip(
                        "Large copies of a window run one after the other; small ones go ahead",
                    )
                    .on_click(p.send(fm(FmMsg::QueueMove { id, transfer, up }))),
            );
        }
    }
    if t.can_retry() {
        let why = retry_blocked(s, t.id);
        row = row.child(
            small("retry", icons::REFRESH, "Retry")
                .tooltip(why.unwrap_or(
                    "Copies only what is missing; a file that stopped half way goes on when its \
                     source is unchanged",
                ))
                .disabled(why.is_some())
                .on_click(p.send(fm(FmMsg::RetryTransfer { id, transfer }))),
        );
    }
    row = row.children(
        t.verified
            .map(|n| p.note(format!("{n} file(s) verified")).text_size(px(12.))),
    );
    let bar = (t.state == TState::Running).then(|| {
        let part = if t.bytes_total > 0 {
            t.bytes_done as f32 / t.bytes_total as f32
        } else {
            0.0
        };
        let speed = t
            .speed(now)
            .map(|b| format!(" · {}/s", human_size(b as u64)))
            .unwrap_or_default();
        let left = (t.left(now).filter(|_| !t.paused))
            .map(|d| format!(" · {} left", clock(d)))
            .unwrap_or_default();
        let all = t.bytes_done >= t.bytes_total && t.done_items >= t.items.len();
        let current = if all && t.opts.verify && !t.items.is_empty() {
            "verifying…"
        } else {
            &t.current
        };
        let text = format!(
            "{} of {}{speed}{left} · {current}",
            human_size(t.bytes_done),
            human_size(t.bytes_total)
        );
        div().max_w(px(700.)).child(progress(p, part, text))
    });
    let dry = match &t.state {
        TState::Previewed(list) => {
            let line = |t: String| p.mono(t).text_size(px(12.));
            Some(
                div()
                    .child(format!("rsync would change {} path(s):", list.len()))
                    .children(list.iter().take(12).map(|l| line(format!("  {l}"))))
                    .when(list.len() > 12, |d| {
                        d.child(p.note(format!("  … and {} more", list.len() - 12)))
                    })
                    .child(
                        small("rsync", icons::PLAY, "Run rsync")
                            .on_click(p.send(fm(FmMsg::RsyncRun { id, transfer }))),
                    ),
            )
        }
        _ => None,
    };
    let errors = (!t.errors.is_empty()).then(|| {
        let danger = c.danger;
        let text = format!("{} error(s)", t.errors.len());
        let lines: Vec<_> = t
            .errors
            .iter()
            .map(|e| p.mono(e.clone()).text_size(px(12.)))
            .collect();
        Fold::new(("transfer-errors", n), false, move |_| {
            div()
                .text_color(danger)
                .child(text.clone())
                .into_any_element()
        })
        .children(lines)
    });
    div()
        .flex()
        .flex_none()
        .flex_col()
        .gap_1()
        .pb_1()
        .border_b_1()
        .border_color(p.cx.theme().border)
        .child(row)
        .children(bar)
        .children(dry)
        .children(errors)
}

// ------------------------------------------------------------------- shelf

/// The shelf (#251): items from anywhere, copied into a pane's folder.
fn shelf(p: &P<'_>, s: &FileSession) -> Vec<AnyElement> {
    let id = s.id;
    let list = &p.m.file_shelf;
    let copy = |side: Side, glyph, place: &str| {
        let why = if list.is_empty() {
            Some("The shelf is empty")
        } else {
            relocate_blocked(s, side)
        };
        let tip = match why {
            Some(w) => w.to_string(),
            None => format!(
                "Copy everything on the shelf into {}; files that exist are asked about",
                s.pane(side).path
            ),
        };
        let text = format!("Copy all to the {place} folder");
        p.button(("shelf", usize::from(side == Side::Remote)), glyph, &text)
            .small()
            .tooltip(tip)
            .disabled(why.is_some())
            .on_click(p.send(fm(FmMsg::ShelfCopy { id, side })))
    };
    let mut v = vec![
        wrap()
            .child(copy(Side::Local, icons::ARROW_LEFT, "left"))
            .child(copy(Side::Remote, icons::ARROW_RIGHT, "right"))
            .child(
                p.act("shelf-clear", Act::Danger, icons::ERASER, "Clear shelf")
                    .small()
                    .tooltip("Empties the shelf; the files stay where they are")
                    .disabled(list.is_empty())
                    .on_click(p.send(fm(FmMsg::ShelfClear(id)))),
            )
            .into_any_element(),
    ];
    if list.is_empty() {
        v.push(
            p.note(
                "Select files or folders and choose Add to shelf (Ctrl+Shift+A) to collect them \
                 here, from any folder and any file window.",
            )
            .into_any_element(),
        );
        return v;
    }
    let cells = list
        .iter()
        .map(|x| {
            let dir = x.path.strip_suffix(x.name.as_str()).unwrap_or(&x.path);
            vec![
                x.name.clone(),
                x.alias.clone(),
                dir.to_string(),
                String::new(),
            ]
        })
        .collect();
    let table = Table::new(
        p,
        format!("files-shelf:{id}"),
        "Shelf",
        vec![
            Col::new("Name").beside(24.),
            Col::new("Computer"),
            Col::new("Folder").grow(),
            Col::action("", 36.),
        ],
        cells,
    )
    .kind(Kind::Fill)
    .row_h(ROW_H)
    .cell(move |row, col, p| {
        let x = p.m.file_shelf.get(row)?;
        Some(match col {
            0 => {
                let glyph = if x.is_dir { icons::FOLDER } else { icons::FILE };
                label(glyph, x.name.clone()).into_any_element()
            }
            3 => tool(("shelf-x", row), icons::X, "Take it off the shelf")
                .on_click(p.send(fm(FmMsg::ShelfRemove { id, index: row })))
                .into_any_element(),
            _ => return None,
        })
    });
    v.push(fill(table));
    v
}

fn fill(t: Table) -> AnyElement {
    div().flex_1().min_h_0().child(t).into_any_element()
}

// ------------------------------------------------------------------ search

/// The Search tab (#253): the search, what it found and what to do with it.
fn search(p: &P<'_>, f: &Fm, s: &FileSession) -> Vec<AnyElement> {
    let id = s.id;
    let Some(v) = &s.search else {
        return vec![
            p.note("Press Ctrl+Shift+F in a pane to search below its folder.")
                .into_any_element(),
        ];
    };
    let local = s.local_side(v.side);
    let run = if v.running {
        wrap().child(Spinner::new()).child(
            p.button("search-stop", icons::STOP, "Cancel")
                .small()
                .on_click(p.send(fm(FmMsg::SearchCancel(id)))),
        )
    } else {
        wrap().child(
            p.button("search-go", icons::SEARCH, "Search")
                .small()
                .on_click(p.send(fm(FmMsg::SearchRun(id)))),
        )
    };
    let mut out = vec![
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .child(
                div()
                    .id("search-box")
                    .w(px(420.))
                    .child(Input::new(&f.search).small())
                    .tooltip(|w, cx| {
                        Tooltip::new(
                            "Words in the name, * and ? over the whole name, and filters: \
                             type:image, ext:pdf;docx, size:>10mb, size:large, dm:today, dm:7d, \
                             dm:2026-11, file:, folder:, content:\"text\"",
                        )
                        .build(w, cx)
                    }),
            )
            .child(run)
            .child(
                div().min_w_0().child(
                    p.mono(format!("in {} on {}", v.root, where_text(s, v.side)))
                        .truncate()
                        .text_color(p.weak()),
                ),
            )
            .into_any_element(),
    ];
    out.extend(
        v.error
            .as_ref()
            .map(|e| p.danger(e.to_string()).into_any_element()),
    );
    if !local && v.hits.is_empty() && !v.running && v.stats.is_none() && v.error.is_none() {
        out.push(
            p.note("On a host the search starts with Search or Enter.")
                .into_any_element(),
        );
    }
    if let Some(st) = &v.stats {
        let mut parts = vec![format!("{} result(s)", v.hits.len())];
        if st.full {
            parts.push(format!("only the first {MAX_HITS}"));
        }
        if st.timed_out {
            parts.push("stopped after 2 minutes".into());
        }
        if st.cancelled {
            parts.push("cancelled".into());
        }
        if st.denied > 0 {
            parts.push(format!("{} folder(s) could not be read", st.denied));
        }
        if st.binary + st.big > 0 {
            parts.push(format!(
                "content not searched: {} binary, {} over 8 MiB",
                st.binary, st.big
            ));
        }
        out.push(p.note(parts.join(" · ")).into_any_element());
    }
    if v.hits.is_empty() {
        return out;
    }
    let content = v.hits.iter().any(|h| h.line.is_some());
    let cells = v
        .hits
        .iter()
        .map(|h| {
            let dir = h.path.strip_suffix(h.name.as_str()).unwrap_or(&h.path);
            let line = h.line.as_ref();
            let size = if h.is_dir || line.is_some() {
                String::new()
            } else {
                human_size(h.size)
            };
            vec![
                h.name.clone(),
                dir.to_string(),
                size,
                time_text(h.mtime),
                line.map_or(String::new(), |(n, t)| format!("{n}: {t}")),
            ]
        })
        .collect();
    let mut cols = vec![
        Col::new("Name").beside(24.),
        Col::new("Folder").grow(),
        Col::new("Size"),
        Col::new("Modified (UTC)").mono(),
    ];
    if content {
        cols.push(Col::new("Line").mono().grow());
    }
    let hit = move |p: &P<'_>, row: usize| {
        let s = crate::files::session(p.m, id)?;
        let v = s.search.as_ref()?;
        Some((v.hits.get(row)?.clone(), v.side, s.mode))
    };
    let table = Table::new(p, format!("files-search:{id}"), "Search", cols, cells)
        .kind(Kind::Fill)
        .row_h(ROW_H)
        .cell(move |row, col, p| {
            if col > 0 {
                return None;
            }
            let (h, ..) = hit(p, row)?;
            let glyph = if h.is_dir { icons::FOLDER } else { icons::FILE };
            Some(label(glyph, h.name).into_any_element())
        })
        .menu(move |row, _, p| {
            let Some((h, side, mode)) = hit(p, row) else {
                return Vec::new();
            };
            let to = if side == Side::Local { "right" } else { "left" };
            // A host without SFTP: no editor, no copy.
            let sftp = mode != Mode::Fallback;
            let edit = !h.is_dir && (side == Side::Local || sftp);
            let index = row;
            let item = |glyph, text: &str, m: FmMsg| Item::new(p, glyph, text, fm(m));
            vec![
                item(
                    icons::FOLDER_OPEN,
                    "Show in its folder",
                    FmMsg::SearchGo { id, index },
                ),
                item(
                    icons::CODE,
                    "Open in the editor",
                    FmMsg::SearchEdit { id, index },
                )
                .enabled(edit),
                item(
                    icons::COPY,
                    &format!("Copy to the {to} folder"),
                    FmMsg::SearchCopy { id, index },
                )
                .enabled(sftp),
                item(
                    icons::FOLDERS,
                    "Add to shelf",
                    FmMsg::SearchShelf { id, index },
                ),
            ]
        })
        .on_double(move |row, _, _| Some(fm(FmMsg::SearchGo { id, index: row })));
    out.push(fill(table));
    out
}

// ---------------------------------------------------------------- disk use

/// The Disk use tab (#259): what takes the room below a folder.
fn usage(p: &P<'_>, s: &FileSession) -> Vec<AnyElement> {
    let id = s.id;
    let Some(v) = &s.usage else {
        return vec![
            p.note("Right-click a folder ▸ Disk use of this folder.")
                .into_any_element(),
        ];
    };
    let mut top = wrap();
    top = if v.running {
        top.child(Spinner::new())
            .child(format!("{} items counted", v.items))
            .child(
                p.button("usage-stop", icons::STOP, "Cancel")
                    .small()
                    .on_click(p.send(fm(FmMsg::UsageCancel(id)))),
            )
    } else {
        let text = if v.scan.is_some() {
            "Scan again"
        } else {
            "Scan"
        };
        top.child(
            p.button("usage-run", icons::DISKS, text)
                .small()
                .tooltip(
                    "Counts every file and folder below; links are not followed, other drives / \
                     file systems are not entered",
                )
                .on_click(p.send(fm(FmMsg::UsageRun(id)))),
        )
    };
    // Where in the tree: each part goes back up to it.
    let root = v.scan.as_ref().map_or(&v.root, |x| &x.root.name).clone();
    let up = |depth: usize, name: String| {
        p.link(("usage-up", depth), name)
            .on_click(p.send(fm(FmMsg::UsageUp { id, depth })))
    };
    top = top.child(up(0, root));
    for (i, n) in v.at.iter().enumerate() {
        top = top.child("›").child(up(i + 1, n.clone()));
    }
    top = top.child(p.note(format!("on {}", where_text(s, v.side))));
    let mut out = vec![top.into_any_element()];
    out.extend(
        v.error
            .as_ref()
            .map(|e| p.danger(e.to_string()).into_any_element()),
    );
    let (Some(sc), Some(node)) = (&v.scan, v.shown()) else {
        if !v.running && v.error.is_none() {
            out.push(
                p.note(format!(
                    "Nothing is counted until you click Scan. Folder: {}",
                    v.root
                ))
                .into_any_element(),
            );
        }
        return out;
    };
    let mut notes = vec![format!(
        "{} in {} files and {} folders",
        human_size(node.bytes),
        node.files,
        node.dirs
    )];
    if node.denied > 0 {
        notes.push(format!(
            "{} folder(s) could not be read: the size is at least this",
            node.denied
        ));
    }
    for (on, text) in [
        (sc.cancelled, "cancelled: not complete"),
        (sc.timed_out, "stopped after 5 minutes: not complete"),
        (sc.full, "stopped at 2 million items: not complete"),
    ] {
        if on {
            notes.push(text.into());
        }
    }
    let text = notes.join(" · ");
    out.push(
        if notes.len() > 1 {
            p.warning(text)
        } else {
            p.note(text)
        }
        .into_any_element(),
    );
    let all = node.bytes.max(1);
    let cells = node
        .children
        .iter()
        .map(|c| {
            vec![
                c.name.clone(),
                human_size(c.bytes),
                format!("{:.1} %", c.bytes as f64 * 100.0 / all as f64),
                if c.is_dir {
                    c.files.to_string()
                } else {
                    String::new()
                },
                if c.denied > 0 {
                    format!("{} not readable", c.denied)
                } else {
                    String::new()
                },
            ]
        })
        .collect();
    // Of a row: name, folder, what is left over, share.
    let rows: std::rc::Rc<Vec<(String, bool, bool, f32)>> = std::rc::Rc::new(
        node.children
            .iter()
            .map(|c| {
                let part = c.bytes as f32 / all as f32;
                (c.name.clone(), c.is_dir, c.rest, part)
            })
            .collect(),
    );
    let (r2, r3) = (rows.clone(), rows.clone());
    let table = Table::new(
        p,
        format!("files-usage:{id}"),
        "Disk use",
        vec![
            Col::new("Name").beside(24.).keep(),
            Col::new("Size"),
            Col::new("Share").width(220.),
            Col::new("Files"),
            Col::new("Note").grow(),
        ],
        cells,
    )
    .kind(Kind::Fill)
    .row_h(ROW_H)
    .cell(move |row, col, p| {
        let (name, dir, rest, part) = rows.get(row)?;
        Some(match col {
            0 => {
                let glyph = if *dir { icons::FOLDER } else { icons::FILE };
                let l = label(glyph, name.clone());
                if *rest { l.text_color(p.weak()) } else { l }.into_any_element()
            }
            2 => progress(p, *part, format!("{:.1} %", part * 100.0))
                .h(px(16.))
                .into_any_element(),
            _ => return None,
        })
    })
    .menu(move |row, _, p| {
        let Some((name, dir, rest, _)) = r2.get(row).cloned() else {
            return Vec::new();
        };
        let into = FmMsg::UsageInto {
            id,
            name: name.clone(),
        };
        let mut v = Vec::new();
        if dir {
            v.push(Item::new(
                p,
                icons::FOLDER_OPEN,
                "Open (what is inside)",
                fm(into),
            ));
        }
        let text = if rest {
            "Show the folder in the pane"
        } else {
            "Show in the pane"
        };
        let go = fm(FmMsg::UsageGo { id, name });
        v.push(Item::new(p, icons::ARROW_RIGHT, text, go));
        v
    })
    .on_double(move |row, _, _| {
        let (name, dir, ..) = r3.get(row)?.clone();
        Some(fm(if dir {
            FmMsg::UsageInto { id, name }
        } else {
            FmMsg::UsageGo { id, name }
        }))
    });
    out.push(fill(table));
    out
}

// ----------------------------------------------------------------- history

/// When a history line was written: UTC time, or "this session" for lines
/// not read back from history.db yet.
pub fn when(at: Option<i64>) -> String {
    at.map_or_else(
        || "this session".into(),
        |t| format!("{} UTC", format_utc(t)),
    )
}

pub fn outcome(p: &P<'_>, o: Outcome) -> (&'static str, Ink) {
    let c = pal(p.cx);
    match o {
        Outcome::Done => ("done", c.success),
        Outcome::Failed => ("failed", c.danger),
        Outcome::Cancelled => ("cancelled", c.warning),
        Outcome::RolledBack => ("rolled back", c.danger),
    }
}

/// The local folder of a transfer line (download target / upload source).
fn local_folder(e: &HistEntry) -> Option<String> {
    if e.kind != HistKind::Transfer {
        return None;
    }
    let mut lines = e.detail.lines();
    if e.title.starts_with("Download") {
        lines.find_map(|l| l.strip_prefix("→ ")).map(str::to_string)
    } else {
        lines.next().map(str::to_string)
    }
}

fn history(p: &P<'_>, s: &FileSession, d: &FileDraft) -> Vec<AnyElement> {
    let id = s.id;
    let dirs = [
        ("All", None),
        ("Uploads", Some(Direction::Upload)),
        ("Downloads", Some(Direction::Download)),
    ];
    let now = dirs
        .iter()
        .find(|x| x.1 == d.history_dir)
        .map_or("All", |x| x.0);
    let items = dirs
        .into_iter()
        .map(|(name, dir)| {
            Item::edit(p, name, dir == d.history_dir, move |d| {
                on(d, id, |d| d.history_dir = dir);
            })
        })
        .collect();
    let mut bar = wrap()
        .child(
            div().w(px(180.)).child(
                p.field("history-filter", &d.history_filter, move |d, t| {
                    on(d, id, |d| d.history_filter = t);
                })
                .placeholder("Filter"),
            ),
        )
        .child(p.choice("history-dir", now, items))
        .child(
            Checkbox::new("history-failed")
                .label("Not done only")
                .tooltip("Failed and cancelled lines only")
                .checked(d.history_failed)
                .on_click(p.edit(move |d, yes: &bool| {
                    on(d, id, |d| d.history_failed = *yes);
                })),
        )
        .child(
            p.button("history-export", icons::EXPORT, "Export…")
                .small()
                .tooltip("The lines shown, as CSV")
                .on_click(p.send(fm(FmMsg::HistoryExport(id)))),
        );
    let ask = |yes: bool| {
        p.edit(move |d: &mut Drafts, _: &ClickEvent| {
            on(d, id, |d| d.history_clear = yes);
        })
    };
    bar = if d.history_clear {
        bar.child("Clear this host's history?")
            .child(
                p.act("history-yes", Act::Danger, icons::TRASH, "Clear")
                    .small()
                    .on_click(p.send(fm(FmMsg::HistoryClear(id)))),
            )
            .child(
                p.button("history-no", icons::X, "Cancel")
                    .small()
                    .on_click(ask(false)),
            )
    } else {
        bar.child(
            p.act("history-clear", Act::Danger, icons::TRASH, "Clear…")
                .small()
                .disabled(s.history.is_empty())
                .on_click(ask(true)),
        )
    };
    let mut out = vec![bar.into_any_element()];
    // Newest first.
    let list: Vec<HistEntry> = history_shown(s, d).into_iter().rev().cloned().collect();
    if list.is_empty() {
        out.push(
            p.note(
                "Nothing here yet: transfers, new / rename / delete / permissions and editor \
                 saves are listed as they happen.",
            )
            .into_any_element(),
        );
        return out;
    }
    let cells = list
        .iter()
        .map(|e| {
            let ms = e.duration_ms.map(|ms| format!("{:.1} s", ms as f64 / 1e3));
            let size = e.bytes.filter(|b| *b > 0).map(human_size);
            vec![
                when(e.at),
                e.title.clone(),
                outcome(p, e.outcome).0.to_string(),
                size.unwrap_or_default(),
                ms.unwrap_or_default(),
                e.method.clone(),
                e.error.lines().next().unwrap_or("").to_string(),
                String::new(),
            ]
        })
        .collect();
    let table = Table::new(
        p,
        format!("files-history:{id}"),
        format!("File history {}", s.host.alias),
        vec![
            Col::new("Time (UTC)").mono(),
            Col::new("Action").beside(24.).grow(),
            Col::new("Outcome"),
            Col::new("Size"),
            Col::new("Duration"),
            Col::new("Method"),
            Col::new("Error").grow(),
            Col::action("", 36.),
        ],
        cells,
    )
    .kind(Kind::Fill)
    .row_h(ROW_H)
    .cell(move |row, col, p| {
        let e = list.get(row)?;
        let tip = |d: Stateful<Div>, t: &str| {
            let t: SharedString = t.to_string().into();
            d.tooltip(move |w, cx| Tooltip::new(t.clone()).build(w, cx))
        };
        Some(match col {
            1 => {
                let glyph = match e.kind {
                    HistKind::Transfer if e.title.starts_with("Upload") => icons::ARROW_RIGHT,
                    HistKind::Transfer => icons::ARROW_LEFT,
                    _ => icons::FOLDER,
                };
                tip(label(glyph, e.title.clone()).id(("hist", row)), &e.detail).into_any_element()
            }
            2 => {
                let (text, c) = outcome(p, e.outcome);
                p.color(c, text).into_any_element()
            }
            6 if !e.error.is_empty() => {
                let line = e.error.lines().next().unwrap_or("").to_string();
                tip(p.danger(line).truncate().id(("hist-e", row)), &e.error).into_any_element()
            }
            7 => {
                let path = local_folder(e)?;
                tool(
                    ("hist-f", row),
                    icons::FOLDER_OPEN,
                    format!("Show {path} in the file manager"),
                )
                .on_click(p.send(fm(FmMsg::HistoryOpenFolder { id, path })))
                .into_any_element()
            }
            _ => return None,
        })
    });
    out.push(fill(table));
    out
}

/// The mark of a finished check, for the dialogs.
pub fn check(p: &P<'_>, ok: bool) -> Div {
    let c = pal(p.cx);
    let (glyph, text, color) = if ok {
        (icons::CHECK_CIRCLE, "Match", c.success)
    } else {
        (icons::X_CIRCLE, "No match", c.danger)
    };
    div()
        .flex()
        .items_center()
        .gap_1()
        .text_color(color)
        .child(icon(glyph))
        .child(text)
}

#[cfg(test)]
mod tests {
    use super::{Duration, clock};

    #[test]
    fn times_left_are_short() {
        let d = Duration::from_secs;
        assert_eq!(
            (clock(d(65)), clock(d(7390))),
            ("1:05".into(), "2:03:10".into())
        );
    }
}
