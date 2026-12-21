//! File windows (#62–#64): WinSCP-style, this computer on the left and the
//! host on the right, transfer queue at the bottom; edit / new / rename /
//! delete / permissions / properties from each pane's toolbar, right-click
//! menu and keys ([`list_keys`], #250). One inner window of the workspace per
//! host (#77), plus its editor window ([`super::text_editor`]).

use std::time::Instant;

use eframe::egui::{self, Color32, RichText};
use egui_extras::Column;
use telepad_app::editor::EdMsg;
use telepad_app::files::{
    Clip, DialogKind, DropMenu, ExtractTo, FileDraft, FileSession, FmMsg, Mode, Move, OpKind,
    PARENT, Pane, ShelfItem, Side, SortCol, Status, TState, batch_preview, crumbs, history_shown,
    op_blocked, other, parse_mode, pause_blocked, place_key, relocate_blocked, retry_blocked,
};
use telepad_app::{Drafts, Model, Msg};
use telepad_core::db::human_size;
use telepad_core::files::compare::{self, Diff, SyncDir};
use telepad_core::files::ops::Measure;
use telepad_core::files::places::Places;
use telepad_core::files::transfer::{Decision, Direction};
use telepad_core::files::transfer::{Options as TransferOptions, TransferMode};
use telepad_core::files::view::Mode as ViewMode;
use telepad_core::files::{Entry, Kind, perm_text, time_text};
use telepad_core::history::{Entry as HistEntry, Kind as HistKind, Outcome};

use super::file_view::{self, UP};
use crate::icons::{self, label as il};
use crate::widgets::{Act, act_button, act_small, act_text, usage_color};

const ROW: f32 = 22.0;

fn send(out: &mut Vec<Msg>, m: FmMsg) {
    out.push(Msg::Files(m));
}

fn red() -> Color32 {
    usage_color(95.0)
}

fn amber() -> Color32 {
    crate::widgets::usage_color(80.0)
}

fn green() -> Color32 {
    usage_color(10.0)
}

/// Files dragged from one pane.
struct DragFiles {
    window: u64,
    from: Side,
    names: Vec<String>,
    /// Dragged with the right button: Copy or Move is asked.
    ask: bool,
}

/// Files dropped from the system's file manager. egui gets no position with
/// them, so they wait for the pointer's first move over the window (#254).
#[derive(Clone)]
struct OsDrop {
    paths: std::sync::Arc<Vec<String>>,
    /// Frames since the pointer is known; its rows are told from the second.
    frames: u8,
}

fn os_drop_id() -> egui::Id {
    egui::Id::unique("files-os-drop")
}

fn silent_paste_id() -> egui::Id {
    egui::Id::unique("files-silent-paste")
}

/// Once a frame before the windows: files dropped from outside, and Ctrl+V
/// with files on the clipboard. egui reports the latter only by the release
/// of a V whose press it swallowed, as there is no text to paste.
pub fn outside_events(ctx: &egui::Context) {
    use egui::{Event, Key};
    let v_seen = egui::Id::unique("files-v-seen");
    let mut seen = ctx.data(|d| d.get_temp(v_seen)).unwrap_or(false);
    let mut silent = false;
    ctx.input(|i| {
        for e in &i.events {
            match e {
                Event::Key {
                    key: Key::V,
                    pressed,
                    modifiers,
                    ..
                } => {
                    silent |= !*pressed && !seen && modifiers.command;
                    seen = *pressed;
                }
                Event::Paste(_) | Event::PasteImage(_) => seen = true,
                _ => {}
            }
        }
    });
    let (dropped, pointer) = ctx.input(|i| {
        let v: Vec<String> = i
            .raw
            .dropped_files
            .iter()
            .map(|f| f.path().display().to_string())
            .collect();
        (v, i.pointer.latest_pos().is_some())
    });
    ctx.data_mut(|d| {
        d.insert_temp(v_seen, seen);
        d.insert_temp(silent_paste_id(), silent);
        if !dropped.is_empty() {
            let paths = std::sync::Arc::new(dropped);
            d.insert_temp(os_drop_id(), OsDrop { paths, frames: 0 });
        } else if let Some(mut o) = d.get_temp::<OsDrop>(os_drop_id()) {
            o.frames += u8::from(pointer);
            if o.frames > 5 {
                // Not over a file list.
                d.remove::<OsDrop>(os_drop_id());
            } else {
                d.insert_temp(os_drop_id(), o);
            }
        }
    });
    if ctx.data(|d| d.get_temp::<OsDrop>(os_drop_id()).is_some()) {
        ctx.request_repaint();
    }
}

/// The files dropped from outside, for the row or list under the pointer.
fn take_os_drop(ctx: &egui::Context) -> Option<Vec<String>> {
    let o = ctx.data(|d| d.get_temp::<OsDrop>(os_drop_id()))?;
    if o.frames < 2 {
        return None;
    }
    ctx.data_mut(|d| d.remove::<OsDrop>(os_drop_id()));
    Some(o.paths.to_vec())
}

/// Items of a pane dropped on a folder (`into`) or list (`None`): copied, or
/// asked about.
fn dropped_on(
    ctx: &egui::Context,
    d: &mut FileDraft,
    drag: &DragFiles,
    to: Side,
    into: Option<String>,
    out: &mut Vec<Msg>,
) {
    let id = drag.window;
    let names = drag.names.clone();
    // Inside one pane it is not clear what is meant: always asked.
    if drag.ask || drag.from == to || ctx.input(|i| i.modifiers.alt) {
        let pos = ctx.pointer_latest_pos().unwrap_or_default();
        d.drop_menu = Some(DropMenu {
            from: drag.from,
            names,
            to,
            into,
            pos: (pos.x, pos.y),
        });
        return;
    }
    let from = drag.from;
    out.push(Msg::Files(match into {
        // The usual Upload / Download.
        None => FmMsg::Copy { id, from, names },
        into => FmMsg::Drop {
            id,
            from,
            names,
            to,
            into,
            mv: false,
        },
    }));
}

/// Copy or Move, where the items were dropped.
fn drop_menu(ui: &egui::Ui, s: &FileSession, d: &mut FileDraft, out: &mut Vec<Msg>) {
    let Some(m) = d.drop_menu.clone() else {
        return;
    };
    let mut close = false;
    let area = egui::Area::new(egui::Id::unique(("files-drop-menu", s.id)))
        .order(egui::Order::Foreground)
        .fixed_pos(egui::pos2(m.pos.0, m.pos.1))
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                let n = m.names.len();
                let what = if n == 1 {
                    m.names[0].clone()
                } else {
                    format!("{n} items")
                };
                ui.label(RichText::new(what).weak());
                for (icon, text, mv) in [
                    (icons::COPY, "Copy here", false),
                    (icons::ARROW_RIGHT, "Move here", true),
                ] {
                    if ui.button(il(icon, text)).clicked() {
                        send(
                            out,
                            FmMsg::Drop {
                                id: s.id,
                                from: m.from,
                                names: m.names.clone(),
                                to: m.to,
                                into: m.into.clone(),
                                mv,
                            },
                        );
                        close = true;
                    }
                }
                close |= ui.button("Cancel").clicked();
            });
        });
    let away = ui.input(|i| i.pointer.any_pressed()) && !area.response.contains_pointer();
    if close || away || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        d.drop_menu = None;
    }
}

/// Telepad itself closing: when work would be lost (unsaved editor text,
/// uncommitted database edits, running transfers …) the leave question
/// lists it first (#99); after Yes (or with nothing to lose) it closes.
pub fn close_guard(ctx: &egui::Context, m: &Model, d: &Drafts, out: &mut Vec<Msg>) {
    if m.quit {
        if !ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        return;
    }
    if !ctx.input(|i| i.viewport().close_requested()) {
        return;
    }
    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
    if d.ws_leave.is_none() {
        out.push(Msg::Wk(telepad_app::workspace::WkMsg::AskQuit));
    }
}

/// One host's file window: an inner window of the workspace. `focused` =
/// it is the top window, so its keys are live.
pub fn files_page(
    ui: &mut egui::Ui,
    m: &Model,
    d: &mut Drafts,
    id: u64,
    focused: bool,
    out: &mut Vec<Msg>,
    now: Instant,
) {
    let Some(s) = m.files.iter().find(|s| s.id == id) else {
        return;
    };
    let Some(dr) = d.files.get_mut(&s.id) else {
        return;
    };
    let shared = Shared {
        places: &m.file_places,
        clip: m.file_clip.as_ref(),
        shelf: &m.file_shelf,
    };
    window(ui, s, dr, &shared, &mut d.tables, focused, out, now);
    quick_look(ui, s, dr, out);
    drop_menu(ui, s, dr, out);
    favorites_dialog(ui, s, dr, out);
    ask(ui, s, &mut d.tables, out);
    dialog(ui, s, dr, out);
    batch_dialog(ui, s, dr, &mut d.tables, out);
    sync_dialog(ui, s, dr, out);
    options_dialog(ui, s, dr, out);
}

/// What all file windows share.
#[derive(Clone, Copy)]
struct Shared<'a> {
    places: &'a std::collections::BTreeMap<String, Places>,
    clip: Option<&'a Clip>,
    shelf: &'a [ShelfItem],
}

#[allow(clippy::too_many_arguments)]
fn window(
    ui: &mut egui::Ui,
    s: &FileSession,
    d: &mut FileDraft,
    shared: &Shared,
    tables: &mut std::collections::BTreeMap<String, telepad_app::grid::TableState>,
    focused: bool,
    out: &mut Vec<Msg>,
    now: Instant,
) {
    let id = s.id;
    egui::Panel::top(("files-top", id)).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(il(icons::FOLDER, &format!("Files — {}", s.host.alias))).strong(),
            );
            if !s.host.is_local() {
                ui.label(RichText::new(s.host.target()).monospace().weak());
            }
            match (s.status, s.mode) {
                (Status::Ready, Mode::Local) => {
                    ui.label(RichText::new("this computer on both sides").weak());
                }
                // A failed connect shows its error and Retry below, not a spinner.
                (Status::Connecting, _) if s.error.is_some() => {}
                (Status::Connecting, _) => {
                    ui.spinner();
                    ui.label("connecting…");
                }
                (Status::Ready, Mode::Sftp) => {
                    ui.label(RichText::new("SFTP").weak());
                }
                (Status::Ready, Mode::Fallback) => {
                    ui.label(
                        RichText::new(format!(
                            "{} no SFTP on the host: copies with scp",
                            icons::WARNING
                        ))
                        .color(usage_color(80.0)),
                    );
                }
            }
            ui.separator();
            ui.checkbox(&mut d.show_hidden, "Hidden files");
            ui.toggle_value(&mut d.show_preview, il(icons::EYE, "Preview"))
                .on_hover_text("A pane showing the selected item; Space: Quick Look");
            ui.separator();
            let ready = s.status == Status::Ready;
            ui.add_enabled_ui(ready, |ui| {
                ui.toggle_value(&mut d.compare, il(icons::NOT_EQUALS, "Compare"))
                    .on_hover_text(
                        "Compare the two folders: mark what is only on one side, newer or of another size",
                    );
                if d.compare {
                    ui.checkbox(&mut d.hide_same, "Hide identical");
                }
                if ui
                    .button(il(icons::SYNC, "Synchronize…"))
                    .on_hover_text("Make one folder match the other (or both ways); shows every change first")
                    .clicked()
                {
                    send(out, FmMsg::SyncOpen(id));
                }
                if ui
                    .button(il(icons::CODE, "Diff"))
                    .on_hover_text(
                        "Open a file of each pane side by side in the editor, differing lines marked                          (select one file in each pane, or one file whose name is in both)",
                    )
                    .clicked()
                {
                    send(out, FmMsg::Diff(id));
                }
                if ui
                    .button(il(icons::FUNNEL, "Transfer settings…"))
                    .on_hover_text(transfer_summary(&s.opts))
                    .clicked()
                {
                    send(out, FmMsg::OptionsOpen(id));
                }
            });
            undo_buttons(ui, s, out);
            match &s.rsync {
                Some(Ok(())) => {
                    ui.checkbox(&mut d.use_rsync, "Use rsync").on_hover_text(
                        "Copies with rsync over this host's SSH login; shows a dry run first",
                    );
                }
                Some(Err(why)) => {
                    ui.label(RichText::new(format!("rsync: {why}")).weak().small());
                }
                None => {}
            }
        });
    });
    // In a small window the file lists keep most of the height.
    let max_queue = (ui.available_height() * 0.4).max(90.0);
    egui::Panel::bottom(("files-queue", id))
        .resizable(true)
        .default_size(190.0f32.min(max_queue))
        .max_size(max_queue)
        .show(ui, |ui| queue(ui, s, d, shared.shelf, tables, out, now));
    egui::CentralPanel::default().show(ui, |ui| {
        if let Some(e) = &s.error {
            ui.colored_label(red(), format!("{} {e}", icons::X_CIRCLE));
            if ui.button(il(icons::REFRESH, "Retry")).clicked() {
                send(out, FmMsg::Retry(id));
            }
            return;
        }
        if s.status != Status::Ready {
            ui.spinner();
            return;
        }
        let keys = keys_for(ui.ctx(), s, d, focused).map(|side| (side, now));
        if let Some(n) = &s.notice {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("{} {n}", icons::INFO));
                if ui.small_button("OK").clicked() {
                    send(out, FmMsg::DismissErrors(id));
                }
            });
        }
        if !s.op_errors.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    red(),
                    format!(
                        "{} {} item(s) could not be changed:",
                        icons::X_CIRCLE,
                        s.op_errors.len()
                    ),
                );
                if ui.small_button("Dismiss").clicked() {
                    send(out, FmMsg::DismissErrors(id));
                }
            });
            egui::ScrollArea::vertical()
                .id_salt(("files-op-errors", id))
                .max_height(70.0)
                .show(ui, |ui| {
                    for e in &s.op_errors {
                        ui.label(RichText::new(e).monospace().small());
                    }
                });
        }
        // Compare directories (#131): one map for both panes, by name.
        let marks = d.compare.then(|| {
            let ci = cfg!(windows) || s.host.is_local();
            telepad_core::files::compare::compare(&s.local.entries, &s.remote.entries, ci)
        });
        if d.show_preview {
            preview_pane(ui, s, d, out, now);
        }
        ui.columns(2, |cols| {
            for (col, side) in cols.iter_mut().zip([Side::Local, Side::Remote]) {
                let keys = keys.filter(|(k, _)| *k == side).map(|(_, now)| now);
                pane(col, s, d, shared, tables, side, marks.as_ref(), keys, out);
            }
        });
    });
}

/// Undo and Redo name what they will do (#255).
fn undo_buttons(ui: &mut egui::Ui, s: &FileSession, out: &mut Vec<Msg>) {
    let id = s.id;
    if let Some((step, redo)) = &s.undoing {
        ui.spinner();
        let what = if *redo { "Redo" } else { "Undo" };
        ui.label(format!("{what}: {}…", step.label));
        return;
    }
    let short = |t: &str| {
        if t.chars().count() > 32 {
            format!("{}…", t.chars().take(31).collect::<String>())
        } else {
            t.to_string()
        }
    };
    for (steps, what, key, msg) in [
        (&s.undo, "Undo", "Ctrl+Z", FmMsg::Undo(id)),
        (&s.redo, "Redo", "Ctrl+Y", FmMsg::Redo(id)),
    ] {
        // Redo only shows after an undo.
        let Some(step) = steps.last() else {
            continue;
        };
        let icon = if what == "Undo" {
            icons::UNDO
        } else {
            icons::REFRESH
        };
        let r = ui
            .button(il(icon, &format!("{what}: {}", short(&step.label))))
            .on_hover_text(format!("{what}: {} ({key})", step.label));
        if r.clicked() {
            send(out, msg);
        }
    }
}

type Marks = std::collections::BTreeMap<String, Diff>;

/// The file list of a pane as a focusable widget (#250): while it has the
/// focus, egui leaves Tab and the arrow keys to it.
fn list_id(id: u64, side: Side) -> egui::Id {
    egui::Id::unique(("files-list", id, side))
}

/// The pane whose list takes this frame's keys. Never while typing in a
/// field or while a dialog or menu is open.
fn keys_for(ctx: &egui::Context, s: &FileSession, d: &FileDraft, focused: bool) -> Option<Side> {
    let side = d.active?;
    let dialog = d.drop_menu.is_some()
        || d.fav_form.is_some()
        || s.dialog.is_some()
        || s.ask.is_some()
        || s.sync.is_some()
        || d.show_opts;
    let lists = [Side::Local, Side::Remote].map(|x| list_id(s.id, x));
    let (focus, modal) = ctx.memory(|m| (m.focused(), m.top_modal_layer().is_some()));
    let other = focus.is_some_and(|f| !lists.contains(&f));
    // What had the focus the frame before, and whether this window was on top.
    let key = egui::Id::unique(("files-focus", s.id));
    let before = ctx.data(|m| m.get_temp::<(Option<egui::Id>, bool)>(key));
    let blocked = dialog || modal || egui::Popup::is_any_open(ctx);
    ctx.data_mut(|m| m.insert_temp(key, (focus, focused && !blocked)));
    if !focused || blocked {
        return None;
    }
    // Coming to the front, the list takes the focus from what opened the
    // window (a sidebar button), not from a field just clicked in it.
    let opened = before.is_none_or(|(last, was_top)| !was_top && focus == last);
    if other && !opened {
        return None;
    }
    let list = list_id(s.id, side);
    if focus != Some(list) {
        ctx.memory_mut(|m| m.request_focus(list));
    }
    // Escape or Enter already left the field when this runs: no more than that.
    let left_field = before
        .and_then(|(last, _)| last)
        .is_some_and(|f| !lists.contains(&f));
    (!other && !left_field).then_some(side)
}

/// This frame's keys on a pane's list (#250). `order`: the rows shown, with
/// `..` when there is one.
#[allow(clippy::too_many_arguments)]
fn list_keys(
    ui: &egui::Ui,
    s: &FileSession,
    d: &mut FileDraft,
    side: Side,
    order: &[&str],
    filters: &mut [String],
    now: Instant,
    out: &mut Vec<Msg>,
) {
    use egui::{Event, Key};
    let id = s.id;
    let (events, held) = ui.input(|i| (i.events.clone(), i.modifiers));
    if ui.data(|m| m.get_temp(silent_paste_id())).unwrap_or(false) {
        send(out, FmMsg::Paste { id, side });
    }
    for e in events {
        let (key, m, repeat) = match e {
            Event::Key {
                key,
                pressed: true,
                modifiers,
                repeat,
                ..
            } => (key, modifiers, repeat),
            // AltGr arrives as Ctrl+Alt.
            Event::Text(t) if (held.ctrl || held.command) == held.alt => {
                d.type_to(side, order, &t, now);
                continue;
            }
            Event::Copy | Event::Cut => {
                let cut = matches!(e, Event::Cut);
                d.typed.clear();
                send(out, FmMsg::Clip { id, side, cut });
                continue;
            }
            Event::Paste(_) => {
                send(out, FmMsg::Paste { id, side });
                continue;
            }
            _ => continue,
        };
        let ctrl = m.ctrl || m.command;
        let step = match key {
            Key::ArrowUp => Some(Move::Up),
            Key::ArrowDown => Some(Move::Down),
            Key::PageUp => Some(Move::PageUp),
            Key::PageDown => Some(Move::PageDown),
            Key::Home => Some(Move::Home),
            Key::End => Some(Move::End),
            // Only the icons view has files side by side.
            Key::ArrowLeft if d.line.contains_key(&side) => Some(Move::Left),
            Key::ArrowRight if d.line.contains_key(&side) => Some(Move::Right),
            _ => None,
        };
        if let Some(step) = step.filter(|_| !m.alt) {
            d.move_cursor(side, order, step, ctrl, m.shift);
            continue;
        }
        let ask = |op, out: &mut Vec<Msg>| {
            // As the toolbar buttons: a blocked operation does nothing.
            if op_blocked(s, d.selected(side).len(), side, op).is_none() {
                send(out, FmMsg::Ask { id, side, op });
            }
        };
        match (key, ctrl, m.alt, m.shift) {
            // Not while held down: one press opens one folder.
            (Key::Enter, true, false, false) if !repeat => {
                let dir = d.open_target(side).and_then(|n| {
                    let e = s.pane(side).entries.iter().find(|e| e.name == n)?;
                    e.is_dir().then(|| folder_path(s, side, &e.name))
                });
                if let Some(path) = dir {
                    let path = Some(path);
                    send(
                        out,
                        FmMsg::TabNew {
                            id,
                            side,
                            path,
                            show: true,
                        },
                    );
                }
            }
            (Key::Space, false, false, false) if !repeat && d.typed.is_empty() => {
                if let Some(name) = d.open_target(side).filter(|n| n != PARENT) {
                    send(
                        out,
                        FmMsg::PreviewOpen {
                            id,
                            side,
                            name,
                            quick: true,
                        },
                    );
                }
            }
            (Key::T, true, false, false) if !repeat => {
                let path = None;
                send(
                    out,
                    FmMsg::TabNew {
                        id,
                        side,
                        path,
                        show: true,
                    },
                );
            }
            (Key::W, true, false, false) if !repeat => {
                let tab = s.shown_tab_id(side);
                send(out, FmMsg::TabClose { id, side, tab });
            }
            (Key::A, true, false, true) if !repeat => send(out, FmMsg::ShelfAdd { id, side }),
            (Key::F, true, false, true) if !repeat => send(out, FmMsg::SearchShow { id, side }),
            (Key::Enter, false, false, false) if !repeat => match d.open_target(side).as_deref() {
                Some(PARENT) => send(out, FmMsg::Up { id, side }),
                Some(n) => {
                    if let Some(e) = s.pane(side).entries.iter().find(|e| e.name == n) {
                        open_entry(s, side, e, out);
                    }
                }
                None => {}
            },
            (Key::Backspace, false, false, false) | (Key::ArrowUp, false, true, false) => {
                send(out, FmMsg::Up { id, side });
            }
            (Key::Tab, false, false, _) => {
                d.active = Some(other(side));
                ui.memory_mut(|m| m.request_focus(list_id(id, other(side))));
            }
            (Key::Escape, false, false, false) => {
                let text = match side {
                    Side::Local => &mut d.local_filter,
                    Side::Remote => &mut d.remote_filter,
                };
                if text.is_empty() && filters.iter().all(String::is_empty) {
                    d.clear_selection(side);
                } else {
                    text.clear();
                    filters.iter_mut().for_each(String::clear);
                }
            }
            (Key::Space, true, false, false) => d.toggle_cursor(side),
            (Key::A, true, false, false) => d.select_all(side, order),
            (Key::F, true, false, false) => {
                ui.memory_mut(|m| m.request_focus(list_id(id, side).with("filter")));
            }
            (Key::L, true, false, false) => {
                edit_path(ui.ctx(), s, d, side);
            }
            (Key::ArrowLeft, false, true, false) => {
                let back = true;
                send(out, FmMsg::Go { id, side, back });
            }
            (Key::ArrowRight, false, true, false) => {
                let back = false;
                send(out, FmMsg::Go { id, side, back });
            }
            (Key::C, true, false, true) => send(out, FmMsg::CopyPath { id, side }),
            (Key::R, true, false, false) | (Key::F6, false, false, false) => {
                send(out, FmMsg::Refresh { id, side });
            }
            (Key::F5, false, false, false) if !repeat => {
                let names = d.selected(side).iter().cloned().collect();
                send(
                    out,
                    FmMsg::Copy {
                        id,
                        from: side,
                        names,
                    },
                );
            }
            (Key::F5, false, false, true) if !repeat => {
                send(out, FmMsg::MoveOver { id, side });
            }
            (Key::D, true, false, false) if !repeat => {
                send(out, FmMsg::Duplicate { id, side });
            }
            (Key::N, true, false, true) | (Key::F7, false, false, false) => {
                ask(OpKind::NewFolder, out);
            }
            (Key::Enter, false, true, false) => ask(OpKind::Properties, out),
            (Key::F4, false, false, false) => ask(OpKind::Edit, out),
            (Key::F2, false, false, false) => ask(OpKind::Rename, out),
            (Key::Delete, false, false, false) => ask(OpKind::Delete, out),
            (Key::Delete, false, false, true) => ask(OpKind::DeleteForever, out),
            (Key::Z, true, false, false) if !repeat => send(out, FmMsg::Undo(id)),
            (Key::Y, true, false, false) | (Key::Z, true, false, true) if !repeat => {
                send(out, FmMsg::Redo(id));
            }
            _ => continue,
        }
        // Letters after another key begin a new name.
        d.typed.clear();
    }
}

/// Enter or double-click: a folder opens in the pane, a file in the editor.
fn open_entry(s: &FileSession, side: Side, e: &Entry, out: &mut Vec<Msg>) {
    let (id, name) = (s.id, e.name.clone());
    if e.is_dir() {
        send(out, FmMsg::Enter { id, side, name });
    } else if s.pane(side).archive.is_some() {
        // Inside an archive files are extracted, not opened.
    } else if e.kind == Kind::File && telepad_core::files::archive::looks_like(&e.name) {
        send(out, FmMsg::ArchiveOpen { id, side, name });
    } else if e.kind != Kind::Other {
        let msg = EdMsg::Open { side, name };
        send(out, FmMsg::Editor { id, msg });
    }
}

/// Back, Forward, Up, Home, Refresh, the path, folders visited last and
/// favorites (#249).
fn navigation(
    ui: &mut egui::Ui,
    s: &FileSession,
    d: &mut FileDraft,
    places: &Places,
    side: Side,
    out: &mut Vec<Msg>,
) {
    let id = s.id;
    let p = s.pane(side);
    for (icon, back, to) in [
        (icons::CARET_LEFT, true, p.back.last()),
        (icons::CARET_RIGHT, false, p.forward.last()),
    ] {
        let name = if back { "Back" } else { "Forward" };
        let r = ui.add_enabled(to.is_some(), egui::Button::new(icon).small());
        let r = match to {
            Some(to) => r.on_hover_text(format!("{name} to {to}")),
            None => r.on_disabled_hover_text(name),
        };
        if r.clicked() {
            send(out, FmMsg::Go { id, side, back });
        }
    }
    for (icon, tip, msg) in [
        (icons::CARET_UP, "Up", FmMsg::Up { id, side }),
        (icons::OVERVIEW, "Home", FmMsg::Home { id, side }),
        (icons::REFRESH, "Refresh", FmMsg::Refresh { id, side }),
    ] {
        if ui.small_button(icon).on_hover_text(tip).clicked() {
            send(out, msg);
        }
    }
    // Room for the two menus after the path.
    let w = (ui.available_width() - 72.0).max(100.0);
    path_bar(ui, s, d, side, w, out);
    let go =
        |ui: &mut egui::Ui, text: String, path: &str| ui.button(text).on_hover_text(path).clicked();
    ui.menu_button(icons::CLOCK, |ui| {
        ui.set_max_width(420.0);
        let mut any = false;
        for path in places.recent.iter().filter(|x| **x != p.path) {
            any = true;
            if go(ui, path.clone(), path) {
                let path = path.clone();
                send(out, FmMsg::Navigate { id, side, path });
                ui.close();
            }
        }
        if !any {
            ui.label(RichText::new("No other folders visited yet").weak());
        }
    })
    .response
    .on_hover_text("Folders visited last");
    ui.menu_button(icons::STAR, |ui| {
        ui.set_max_width(420.0);
        for f in &places.favorites {
            if go(ui, il(icons::FOLDER, &f.name), &f.path) {
                let path = f.path.clone();
                send(out, FmMsg::OpenFavorite { id, side, path });
                ui.close();
            }
        }
        if !places.favorites.is_empty() {
            ui.separator();
        }
        let add = !p.path.is_empty() && !places.is_favorite(&p.path);
        let r = ui.add_enabled(add, egui::Button::new(il(icons::PLUS, "Add this folder")));
        if r.clicked() {
            let path = p.path.clone();
            send(out, FmMsg::AddFavorite { id, side, path });
            ui.close();
        }
        let r = ui.add_enabled(
            !places.favorites.is_empty(),
            egui::Button::new(il(icons::EDIT, "Edit favorites…")),
        );
        if r.clicked() {
            send(out, FmMsg::EditFavorites { id, side });
            ui.close();
        }
    })
    .response
    .on_hover_text("Favorites");
}

/// The path as its clickable parts, or as a text box after a click beside
/// them or Ctrl+L (#249).
fn path_bar(
    ui: &mut egui::Ui,
    s: &FileSession,
    d: &mut FileDraft,
    side: Side,
    w: f32,
    out: &mut Vec<Msg>,
) {
    let id = s.id;
    let p = s.pane(side);
    let text_id = list_id(id, side).with("path");
    let path = match side {
        Side::Local => &mut d.local_path,
        Side::Remote => &mut d.remote_path,
    };
    if d.edit_path.contains(&side) || p.path.is_empty() {
        let r = ui.add(
            egui::TextEdit::singleline(path)
                .id(text_id)
                .desired_width(w)
                .font(egui::TextStyle::Monospace),
        );
        if r.gained_focus() {
            d.active = Some(side);
        }
        if r.lost_focus() {
            d.edit_path.remove(&side);
            if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                let path = path.clone();
                send(out, FmMsg::Navigate { id, side, path });
            } else {
                path.clone_from(&p.path);
            }
        }
        return;
    }
    let size = egui::vec2(w, ui.spacing().interact_size.y);
    let (rect, bar) = ui.allocate_exact_size(size, egui::Sense::click());
    bar.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Edit path {}", p.path))
    });
    ui.painter()
        .rect_filled(rect, 2.0, ui.visuals().text_edit_bg_color());
    let parts = crumbs(s.local_side(side), &p.path);
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let width = |t: &str| {
        ui.painter()
            .layout_no_wrap(t.to_string(), font.clone(), Color32::WHITE)
            .size()
            .x
            + 8.0
    };
    let sep_w = width(icons::CARET_RIGHT);
    // As many of the last parts as fit, with room left to click beside them.
    let mut room = w - 2.0 * sep_w - 16.0;
    let mut first = parts.len();
    for (name, _) in parts.iter().rev() {
        room -= width(name) + sep_w;
        if room < 0.0 && first < parts.len() {
            break;
        }
        first -= 1;
    }
    let mut go: Option<String> = None;
    let inner = rect.shrink2(egui::vec2(2.0, 0.0));
    // A child of its own: the row goes on after the whole bar.
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    {
        let ui = &mut child;
        ui.set_clip_rect(inner.intersect(ui.clip_rect()));
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.spacing_mut().button_padding.x = 4.0;
        if first > 0 {
            ui.menu_button("…", |ui| {
                for (name, full) in &parts[..first] {
                    if ui.button(name).on_hover_text(full).clicked() {
                        go = Some(full.clone());
                        ui.close();
                    }
                }
            });
        }
        for (i, (name, full)) in parts.iter().enumerate().skip(first) {
            if i > 0 {
                ui.add(
                    egui::Label::new(RichText::new(icons::CARET_RIGHT).weak().small())
                        .selectable(false),
                );
            }
            let b = egui::Button::new(RichText::new(name).monospace())
                .frame_when_inactive(false)
                // The whole height of the bar: no strip beside them to hit.
                .min_size(egui::vec2(0.0, inner.height()))
                .truncate();
            if ui.add(b).on_hover_text(full).clicked() {
                go = Some(full.clone());
            }
        }
    }
    if let Some(path) = go {
        d.active = Some(side);
        send(out, FmMsg::Navigate { id, side, path });
    } else if bar
        .on_hover_cursor(egui::CursorIcon::Text)
        .on_hover_text("Click to type a path (Ctrl+L)")
        .clicked()
    {
        edit_path(ui.ctx(), s, d, side);
    }
}

/// Turn the path into a text box with all of it selected, as an address bar.
fn edit_path(ctx: &egui::Context, s: &FileSession, d: &mut FileDraft, side: Side) {
    use egui::text::{CCursor, CCursorRange};
    let text_id = list_id(s.id, side).with("path");
    let path = &s.pane(side).path;
    let all = CCursorRange::two(CCursor::new(0), CCursor::new(path.chars().count()));
    let mut state = egui::TextEdit::load_state(ctx, text_id).unwrap_or_default();
    state.cursor.set_char_range(Some(all));
    state.store(ctx, text_id);
    match side {
        Side::Local => d.local_path.clone_from(path),
        Side::Remote => d.remote_path.clone_from(path),
    }
    d.active = Some(side);
    d.edit_path.insert(side);
    ctx.memory_mut(|m| m.request_focus(text_id));
}

/// The preview pane (#252): the item the keys are on in the active pane,
/// read once the selection rests on it.
fn preview_pane(
    ui: &mut egui::Ui,
    s: &FileSession,
    d: &mut FileDraft,
    out: &mut Vec<Msg>,
    now: Instant,
) {
    let id = s.id;
    let target = d.active.and_then(|side| {
        let n = d.open_target(side)?;
        (n != PARENT).then_some((side, n))
    });
    let current = s.preview.as_ref().map(|p| (p.side, p.name.clone()));
    if target.is_some() && target != current {
        match d.preview_due(target.clone(), now) {
            Some(name) => {
                let side = target.as_ref().map_or(Side::Local, |t| t.0);
                send(
                    out,
                    FmMsg::PreviewOpen {
                        id,
                        side,
                        name,
                        quick: false,
                    },
                );
            }
            None => ui.ctx().request_repaint_after(FileDraft::PREVIEW_DELAY),
        }
    }
    egui::Panel::right(("files-preview", id))
        .resizable(true)
        .default_size(320.0)
        .size_range(200.0..=900.0)
        .show(ui, |ui| match &s.preview {
            Some(p)
                if target
                    .as_ref()
                    .is_some_and(|t| t.0 == p.side && t.1 == p.name) =>
            {
                super::preview::body(ui, s, p, out);
            }
            _ => {
                ui.label(RichText::new("Select a file or folder to see it here.").weak());
            }
        });
}

/// Quick Look (#252): Space shows the item large; the arrows go on to the
/// next one, Space or Esc closes.
fn quick_look(ui: &mut egui::Ui, s: &FileSession, d: &mut FileDraft, out: &mut Vec<Msg>) {
    use egui::Key;
    let id = s.id;
    let Some(p) = s.preview.as_ref().filter(|p| p.quick) else {
        return;
    };
    let side = p.side;
    let room = ui.ctx().content_rect().size();
    let modal = egui::Modal::new(egui::Id::unique(("files-quick-look", id))).show(ui.ctx(), |ui| {
        ui.set_width((room.x - 120.0).clamp(300.0, 1100.0));
        ui.set_height((room.y - 160.0).clamp(200.0, 800.0));
        super::preview::body(ui, s, p, out);
    });
    let (close, step) = ui.input(|i| {
        let close = i.key_pressed(Key::Space) || i.key_pressed(Key::Escape);
        let step = if i.key_pressed(Key::ArrowDown) || i.key_pressed(Key::ArrowRight) {
            Some(Move::Down)
        } else if i.key_pressed(Key::ArrowUp) || i.key_pressed(Key::ArrowLeft) {
            Some(Move::Up)
        } else {
            None
        };
        (close, step)
    });
    if close || modal.should_close() {
        send(out, FmMsg::PreviewClose(id));
        return;
    }
    if let Some(step) = step {
        let order = d.order.get(&side).cloned().unwrap_or_default();
        let order: Vec<&str> = order.iter().map(String::as_str).collect();
        d.move_cursor(side, &order, step, false, false);
        if let Some(name) = d.open_target(side).filter(|n| n != PARENT) {
            send(
                out,
                FmMsg::PreviewOpen {
                    id,
                    side,
                    name,
                    quick: true,
                },
            );
        }
    }
}

/// Full path of an item of the folder shown.
fn folder_path(s: &FileSession, side: Side, name: &str) -> String {
    telepad_app::files::join(s.local_side(side), &s.pane(side).path, name)
}

/// The tabs of a pane (#251): click shows, middle click closes, the
/// right-click menu pins, moves and closes.
fn pane_tabs(ui: &mut egui::Ui, s: &FileSession, side: Side, out: &mut Vec<Msg>) {
    let id = s.id;
    let tabs = s.pane_tabs(side);
    let shown = s.shown_tab(side);
    let local = s.local_side(side);
    crate::widgets::tab_bar(ui, |ui| {
        for (i, t) in tabs.iter().enumerate() {
            let path = s.tab_path(side, i);
            let name = crumbs(local, path)
                .pop()
                .map_or_else(|| path.to_string(), |(n, _)| n);
            let text = if t.pinned {
                format!("{} {name}", icons::LOCK)
            } else {
                name
            };
            let tab = t.id;
            let r = crate::widgets::tab(ui, i == shown, text).on_hover_text(path);
            if r.clicked() {
                send(out, FmMsg::TabShow { id, side, tab });
            }
            if r.middle_clicked() {
                send(out, FmMsg::TabClose { id, side, tab });
            }
            r.context_menu(|ui| {
                let pin = if t.pinned { "Unpin" } else { "Pin" };
                let items = [
                    (il(icons::LOCK, pin), true, FmMsg::TabPin { id, side, tab }),
                    (
                        il(icons::CARET_LEFT, "Move left"),
                        i > 0 && tabs[i - 1].pinned == t.pinned,
                        FmMsg::TabMove {
                            id,
                            side,
                            tab,
                            by: -1,
                        },
                    ),
                    (
                        il(icons::CARET_RIGHT, "Move right"),
                        i + 1 < tabs.len() && tabs[i + 1].pinned == t.pinned,
                        FmMsg::TabMove {
                            id,
                            side,
                            tab,
                            by: 1,
                        },
                    ),
                    (
                        il(icons::X, "Close (Ctrl+W, middle click)"),
                        !t.pinned,
                        FmMsg::TabClose { id, side, tab },
                    ),
                ];
                for (text, on, msg) in items {
                    let b = ui.add_enabled(on, egui::Button::new(text));
                    let b = if t.pinned && !on {
                        b.on_disabled_hover_text("Unpin it first")
                    } else {
                        b
                    };
                    if b.clicked() {
                        send(out, msg);
                        ui.close();
                    }
                }
            });
        }
    });
}

fn search_box(id: u64) -> egui::Id {
    egui::Id::unique(("files-search-box", id))
}

/// The Search tab (#253): the search, what it found and what to do with it.
fn search_view(
    ui: &mut egui::Ui,
    s: &FileSession,
    d: &mut FileDraft,
    tables: &mut std::collections::BTreeMap<String, telepad_app::grid::TableState>,
    out: &mut Vec<Msg>,
    now: Instant,
) {
    use crate::table::{self, Col as TCol, Ev, Kind as TKind, Spec};
    let id = s.id;
    let Some(v) = &s.search else {
        ui.label(RichText::new("Press Ctrl+Shift+F in a pane to search below its folder.").weak());
        return;
    };
    let local = s.local_side(v.side);
    let place = where_text(s, v.side);
    ui.horizontal(|ui| {
        let r = ui.add(
            egui::TextEdit::singleline(&mut d.search_text)
                .id(search_box(id))
                .hint_text(format!("{} name, *.log, size:>10mb, dm:7d, content:\"text\"", icons::SEARCH))
                .desired_width(ui.available_width().min(420.0)),
        );
        r.clone().on_hover_text(
            "Words in the name, * and ? over the whole name, and filters: type:image, ext:pdf;docx, size:>10mb, size:large, dm:today, dm:7d, dm:2026-11, file:, folder:, content:\"text\"",
        );
        if std::mem::take(&mut d.search_focus) {
            r.request_focus();
        }
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if r.changed() && local {
            // This computer: results follow the typing; a new letter stops
            // the search before it.
            if v.running {
                send(out, FmMsg::SearchCancel(id));
            }
            d.search_wait = None;
        }
        let typed = !d.search_text.trim().is_empty() && d.search_text.trim() != v.text;
        if local && typed && !v.running {
            if d.search_due(now) {
                send(out, FmMsg::SearchRun(id));
            } else {
                ui.ctx().request_repaint_after(FileDraft::SEARCH_DELAY);
            }
        }
        if v.running {
            ui.spinner();
            if ui.button(il(icons::STOP, "Cancel")).clicked() {
                send(out, FmMsg::SearchCancel(id));
            }
        } else if ui.button(il(icons::SEARCH, "Search")).clicked() || enter {
            send(out, FmMsg::SearchRun(id));
        }
        ui.add(
            egui::Label::new(RichText::new(format!("in {} on {place}", v.root)).weak().monospace())
                .truncate(),
        );
    });
    if let Some(e) = &v.error {
        ui.colored_label(red(), format!("{} {e}", icons::X_CIRCLE));
    }
    if !local && v.hits.is_empty() && !v.running && v.stats.is_none() && v.error.is_none() {
        ui.label(RichText::new("On a host the search starts with Search or Enter.").weak());
    }
    if let Some(st) = &v.stats {
        let mut parts = vec![format!("{} result(s)", v.hits.len())];
        if st.full {
            parts.push(format!(
                "only the first {}",
                telepad_core::files::search::MAX_HITS
            ));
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
        ui.label(RichText::new(parts.join(" · ")).weak());
    }
    if v.hits.is_empty() {
        return;
    }
    let content = v.hits.iter().any(|h| h.line.is_some());
    let cells: Vec<Vec<String>> = v
        .hits
        .iter()
        .map(|h| {
            let dir = h.path.strip_suffix(h.name.as_str()).unwrap_or(&h.path);
            let line = h
                .line
                .as_ref()
                .map_or(String::new(), |(n, t)| format!("{n}: {t}"));
            vec![
                h.name.clone(),
                dir.to_string(),
                if h.is_dir || h.line.is_some() {
                    String::new()
                } else {
                    human_size(h.size)
                },
                time_text(h.mtime),
                line,
            ]
        })
        .collect();
    let mut cols = vec![
        TCol::new("Name").initial(220.0),
        TCol::new("Folder").initial(260.0),
        TCol::new("Size"),
        TCol::new("Modified (UTC)"),
    ];
    if content {
        cols.push(TCol::new("Line").remainder());
    }
    let spec = Spec::new(("files-search", id), "Search", &cols)
        .kind(TKind::Fill)
        .row_h(ROW);
    let st = table::state_in(tables, format!("files-search:{id}"));
    let o = table::show(ui, &spec, st, &cells, |ui, ev| match ev {
        Ev::Cell { row, col } => {
            let h = &v.hits[row];
            match col {
                0 => {
                    let icon = if h.is_dir { icons::FOLDER } else { icons::INFO };
                    cell(ui, format!("{icon} {}", h.name));
                }
                4 => cell(ui, RichText::new(&cells[row][4]).monospace().small()),
                c => table::weak(ui, &cells[row][c]),
            }
        }
        Ev::Menu { row, .. } => {
            let h = &v.hits[row];
            let other = if v.side == Side::Local {
                "right"
            } else {
                "left"
            };
            // A host without SFTP: no editor, no copy (Upload / Download
            // in the panes still work).
            let sftp = (s.mode != Mode::Fallback)
                .then_some(())
                .ok_or("Needs SFTP on the host");
            let edit = if h.is_dir {
                Err("Select a file")
            } else if v.side == Side::Remote {
                sftp
            } else {
                Ok(())
            };
            let items = [
                (
                    il(icons::FOLDER_OPEN, "Show in its folder"),
                    Ok(()),
                    FmMsg::SearchGo { id, index: row },
                ),
                (
                    il(icons::CODE, "Open in the editor"),
                    edit,
                    FmMsg::SearchEdit { id, index: row },
                ),
                (
                    il(icons::COPY, &format!("Copy to the {other} folder")),
                    sftp,
                    FmMsg::SearchCopy { id, index: row },
                ),
                (
                    il(icons::FOLDERS, "Add to shelf"),
                    Ok(()),
                    FmMsg::SearchShelf { id, index: row },
                ),
            ];
            for (text, on, msg) in items {
                let r = ui.add_enabled(on.is_ok(), egui::Button::new(text));
                if let Err(why) = on {
                    r.on_disabled_hover_text(why);
                } else if r.clicked() {
                    send(out, msg);
                    ui.close();
                }
            }
        }
        _ => {}
    });
    if let Some((row, _)) = o.double_clicked {
        send(out, FmMsg::SearchGo { id, index: row });
    }
    out.extend(o.msgs);
}

/// The shelf (#251): items from anywhere, copied into a pane's folder.
fn shelf_view(
    ui: &mut egui::Ui,
    s: &FileSession,
    shelf: &[ShelfItem],
    tables: &mut std::collections::BTreeMap<String, telepad_app::grid::TableState>,
    out: &mut Vec<Msg>,
) {
    use crate::table::{self, Col as TCol, Ev, Kind as TKind, Spec};
    let id = s.id;
    ui.horizontal_wrapped(|ui| {
        for side in [Side::Local, Side::Remote] {
            let arrow = if side == Side::Local {
                icons::ARROW_LEFT
            } else {
                icons::ARROW_RIGHT
            };
            let place = if side == Side::Local { "left" } else { "right" };
            let why = if shelf.is_empty() {
                Some("The shelf is empty")
            } else {
                relocate_blocked(s, side)
            };
            let text = il(arrow, &format!("Copy all to the {place} folder"));
            let r = ui.add_enabled(why.is_none(), egui::Button::new(text));
            let r = match why {
                Some(w) => r.on_disabled_hover_text(w),
                None => r.on_hover_text(format!(
                    "Copy everything on the shelf into {}; files that exist are asked about",
                    s.pane(side).path
                )),
            };
            if r.clicked() {
                send(out, FmMsg::ShelfCopy { id, side });
            }
        }
        if act_button(
            ui,
            !shelf.is_empty(),
            Act::Danger,
            &il(icons::ERASER, "Clear shelf"),
        )
        .on_hover_text("Empties the shelf; the files stay where they are")
        .clicked()
        {
            send(out, FmMsg::ShelfClear(id));
        }
    });
    if shelf.is_empty() {
        ui.label(
            RichText::new(
                "Select files or folders and choose Add to shelf (Ctrl+Shift+A) to collect them here, from any folder and any file window.",
            )
            .weak(),
        );
        return;
    }
    let cells: Vec<Vec<String>> = shelf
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
    let cols = [
        TCol::new("Name").initial(200.0),
        TCol::new("Computer"),
        TCol::new("Folder").remainder(),
        TCol::action(""),
    ];
    let spec = Spec::new(("files-shelf", id), "Shelf", &cols)
        .kind(TKind::Fill)
        .row_h(ROW);
    let st = table::state_in(tables, format!("files-shelf:{id}"));
    let o = table::show(ui, &spec, st, &cells, |ui, ev| {
        if let Ev::Cell { row, col } = ev {
            let x = &shelf[row];
            match col {
                0 => {
                    let icon = if x.is_dir { icons::FOLDER } else { icons::INFO };
                    cell(ui, format!("{icon} {}", x.name));
                }
                3 => {
                    if ui
                        .small_button(icons::X)
                        .on_hover_text("Take it off the shelf")
                        .clicked()
                    {
                        send(out, FmMsg::ShelfRemove { id, index: row });
                    }
                }
                c => table::weak(ui, &cells[row][c]),
            }
        }
    });
    out.extend(o.msgs);
}

/// Batch rename (#257): the rules on top, old and new names below.
fn batch_dialog(
    ui: &mut egui::Ui,
    s: &FileSession,
    d: &mut FileDraft,
    tables: &mut std::collections::BTreeMap<String, telepad_app::grid::TableState>,
    out: &mut Vec<Msg>,
) {
    use crate::table::{self, Col as TCol, Ev, Kind as TKind, Spec};
    use telepad_core::files::batch::{Case, Line, Place, Rules, State, ready};
    type Shown = std::sync::Arc<Result<Vec<Line>, String>>;
    let id = s.id;
    let Some(dl) = &s.dialog else {
        return;
    };
    let DialogKind::BatchRename { items } = &dl.kind else {
        return;
    };
    let place = where_text(s, dl.side);
    let modal = egui::Modal::new(egui::Id::unique(("files-batch", id))).show(ui.ctx(), |ui| {
        ui.set_width(760.0f32.min(ui.ctx().content_rect().width() - 40.0));
        ui.heading(format!("Rename {} items", items.len()));
        ui.label(
            RichText::new(format!("in {} on {place}", dl.dir))
                .monospace()
                .weak(),
        );
        let b = &mut d.batch;
        let text = |ui: &mut egui::Ui, v: &mut String, w: f32| {
            ui.add(egui::TextEdit::singleline(v).desired_width(w));
        };
        let places = |ui: &mut egui::Ui, p: &mut Place| {
            ui.radio_value(p, Place::Before, "before the name");
            ui.radio_value(p, Place::After, "after it");
        };
        let grid = egui::Grid::new(("files-batch-rules", id)).num_columns(2);
        grid.spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label("Find");
            ui.horizontal(|ui| {
                text(ui, &mut b.find, 200.0);
                ui.label("replace with");
                text(ui, &mut b.replace, 200.0);
                ui.checkbox(&mut b.regex, "Regex").on_hover_text(
                    "A regular expression; $1 or ${1} in the replacement is its first group",
                );
                ui.checkbox(&mut b.match_case, "Match case");
            });
            ui.end_row();
            ui.label("Letters");
            ui.horizontal(|ui| {
                ui.radio_value(&mut b.case, Case::Keep, "as they are");
                ui.radio_value(&mut b.case, Case::Lower, "lower case");
                ui.radio_value(&mut b.case, Case::Upper, "UPPER CASE");
            });
            ui.end_row();
            ui.label("Add before");
            ui.horizontal(|ui| {
                text(ui, &mut b.prefix, 200.0);
                ui.label("add after");
                text(ui, &mut b.suffix, 200.0);
            });
            ui.end_row();
            ui.checkbox(&mut b.date, "Date modified");
            ui.add_enabled_ui(b.date, |ui| {
                ui.horizontal(|ui| places(ui, &mut b.date_place));
            });
            ui.end_row();
            ui.checkbox(&mut b.number, "Number");
            ui.add_enabled_ui(b.number, |ui| {
                ui.horizontal(|ui| {
                    ui.label("from");
                    ui.add(egui::DragValue::new(&mut b.start));
                    ui.label("digits");
                    ui.add(egui::DragValue::new(&mut b.width).range(1..=12));
                    places(ui, &mut b.number_place);
                });
            });
            ui.end_row();
            ui.label("Separator");
            ui.horizontal(|ui| {
                text(ui, &mut b.separator, 40.0);
                ui.checkbox(&mut b.extension, "Also change the extension")
                    .on_hover_text("Otherwise the part after the last dot of a file stays");
                if ui.button("Clear rules").clicked() {
                    *b = Rules::default();
                }
            });
            ui.end_row();
        });
        // Worked out again only when a rule or the items change.
        let key = egui::Id::unique(("files-batch-preview", id));
        let which = {
            use std::hash::{Hash, Hasher};
            let mut h = std::hash::DefaultHasher::new();
            dl.dir.hash(&mut h);
            for e in items {
                (&e.name, e.mtime).hash(&mut h);
            }
            h.finish()
        };
        let known: Option<(Rules, u64, Shown)> = ui.data(|m| m.get_temp(key));
        let shown: Shown = match known {
            Some((r, w, v)) if r == d.batch && w == which => v,
            _ => {
                let v: Shown =
                    std::sync::Arc::new(batch_preview(s, d).unwrap_or_else(|| Ok(vec![])));
                let entry = (d.batch.clone(), which, v.clone());
                ui.data_mut(|m| m.insert_temp(key, entry));
                v
            }
        };
        let none = Vec::new();
        let lines = shown.as_ref().as_ref().unwrap_or(&none);
        let bad = lines.iter().filter(|l| l.state.conflict()).count();
        let n = lines.iter().filter(|l| l.state == State::Renamed).count();
        ui.horizontal(|ui| match shown.as_ref() {
            Err(e) => {
                ui.colored_label(red(), format!("{} Find: {e}", icons::X_CIRCLE));
            }
            Ok(_) if bad > 0 => {
                ui.colored_label(
                    red(),
                    format!("{} {bad} name(s) are not possible", icons::X_CIRCLE),
                );
            }
            Ok(_) => {
                ui.label(
                    RichText::new(format!("{n} of {} items get a new name", items.len())).weak(),
                );
            }
        });
        let cells: Vec<Vec<String>> = lines
            .iter()
            .map(|l| vec![l.from.clone(), l.to.clone(), l.state.text()])
            .collect();
        let cols = [
            TCol::new("Old name").initial(260.0),
            TCol::new("New name").initial(260.0),
            TCol::new("Note").remainder(),
        ];
        let spec = Spec::new(("files-batch-table", id), "Batch rename", &cols)
            .kind(TKind::Fill)
            .row_h(ROW);
        let h = (ui.ctx().content_rect().height() * 0.4).clamp(140.0, 380.0);
        ui.allocate_ui(egui::vec2(ui.available_width(), h), |ui| {
            let st = table::state_in(tables, format!("files-batch:{id}"));
            let o = table::show(ui, &spec, st, &cells, |ui, ev| {
                if let Ev::Cell { row, col } = ev {
                    let l = &lines[row];
                    let t = RichText::new(&cells[row][col]);
                    cell(
                        ui,
                        match (col, &l.state) {
                            (1 | 2, x) if x.conflict() => t.color(red()),
                            (_, State::Unchanged) => t.weak(),
                            _ => t,
                        },
                    );
                }
            });
            out.extend(o.msgs);
        });
        if let Some(e) = &dl.error {
            ui.colored_label(red(), format!("{} {e}", icons::X_CIRCLE));
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if dl.busy {
                ui.spinner();
            }
            let ok = !dl.busy && shown.is_ok() && ready(lines);
            if act_button(ui, ok, Act::Edit, &il(icons::EDIT, &format!("Rename {n}"))).clicked() {
                send(out, FmMsg::Confirm(id));
            }
            if ui
                .add_enabled(!dl.busy, egui::Button::new("Cancel"))
                .clicked()
            {
                send(out, FmMsg::CloseDialog(id));
            }
        });
    });
    if modal.should_close() && !dl.busy {
        send(out, FmMsg::CloseDialog(id));
    }
}

/// Edit favorites (#249): names, order, remove; nothing changes before Save.
fn favorites_dialog(ui: &mut egui::Ui, s: &FileSession, d: &mut FileDraft, out: &mut Vec<Msg>) {
    let id = s.id;
    let Some((side, rows)) = &mut d.fav_form else {
        return;
    };
    let place = where_text(s, *side);
    let mut close = false;
    let modal = egui::Modal::new(egui::Id::unique(("files-favorites", id))).show(ui.ctx(), |ui| {
        ui.set_width(560.0);
        ui.heading(format!("Favorites on {place}"));
        ui.add_space(6.0);
        let (mut swap, mut remove) = (None, None);
        egui::ScrollArea::vertical()
            .max_height(360.0)
            .show(ui, |ui| {
                let last = rows.len().saturating_sub(1);
                for (i, f) in rows.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut f.name).desired_width(170.0));
                        let up = egui::Button::new(icons::CARET_UP).small();
                        if ui.add_enabled(i > 0, up).on_hover_text("Move up").clicked() {
                            swap = Some((i, i - 1));
                        }
                        let down = egui::Button::new(icons::CARET_DOWN).small();
                        if ui
                            .add_enabled(i < last, down)
                            .on_hover_text("Move down")
                            .clicked()
                        {
                            swap = Some((i, i + 1));
                        }
                        if act_small(ui, true, Act::Danger, icons::TRASH)
                            .on_hover_text("Remove from favorites")
                            .clicked()
                        {
                            remove = Some(i);
                        }
                        ui.add(
                            egui::Label::new(RichText::new(&f.path).monospace().weak()).truncate(),
                        )
                        .on_hover_text(&f.path);
                    });
                }
                if rows.is_empty() {
                    ui.label(RichText::new("No favorites left").weak());
                }
            });
        if let Some((a, b)) = swap {
            rows.swap(a, b);
        }
        if let Some(i) = remove {
            rows.remove(i);
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button(il(icons::SAVE, "Save")).clicked() {
                send(out, FmMsg::SaveFavorites(id));
            }
            close = ui.button("Cancel").clicked();
        });
    });
    if close || modal.should_close() {
        d.fav_form = None;
    }
}

#[allow(clippy::too_many_arguments)]
fn pane(
    ui: &mut egui::Ui,
    s: &FileSession,
    d: &mut FileDraft,
    shared: &Shared,
    tables: &mut std::collections::BTreeMap<String, telepad_app::grid::TableState>,
    side: Side,
    marks: Option<&Marks>,
    keys: Option<Instant>,
    out: &mut Vec<Msg>,
) {
    // A narrow window: the table scrolls inside its own half, never over the other.
    let half = ui.max_rect().intersect(ui.clip_rect());
    ui.set_clip_rect(half);
    let id = s.id;
    let p: &Pane = s.pane(side);
    ui.horizontal(|ui| {
        let (icon, title) = match side {
            Side::Local => (icons::DESKTOP, "This computer".to_string()),
            Side::Remote if s.host.is_local() => (icons::DESKTOP, "This computer".to_string()),
            Side::Remote => (icons::DISKS, s.host.alias.clone()),
        };
        let mut t = RichText::new(il(icon, &title)).strong();
        // The pane the keys act on.
        if d.active == Some(side) {
            t = t.color(ui.visuals().hyperlink_color);
        }
        ui.label(t);
        if p.loading {
            ui.spinner();
        }
        let filter = match side {
            Side::Local => &mut d.local_filter,
            Side::Remote => &mut d.remote_filter,
        };
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let r = ui.add(
                egui::TextEdit::singleline(filter)
                    .id(list_id(id, side).with("filter"))
                    .hint_text(format!("{} filter", icons::SEARCH))
                    .desired_width(130.0),
            );
            if r.gained_focus() {
                d.active = Some(side);
            }
            // On to the rows found.
            if r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::ArrowDown)) {
                r.surrender_focus();
            }
        });
    });
    if s.pane_tabs(side).len() > 1 {
        pane_tabs(ui, s, side, out);
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let none = Places::default();
        let places = shared.places.get(place_key(s, side)).unwrap_or(&none);
        navigation(ui, s, d, places, side, out);
    });
    // The mouse's side buttons, over this pane.
    if ui.rect_contains_pointer(half) {
        for (button, back) in [
            (egui::PointerButton::Extra1, true),
            (egui::PointerButton::Extra2, false),
        ] {
            if ui.input(|i| i.pointer.button_pressed(button)) {
                d.active = Some(side);
                send(out, FmMsg::Go { id, side, back });
            }
        }
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        toolbar(ui, s, d, side, out);
        file_view::menu(ui, s, side, shared.places, out);
    });
    if let Some(e) = &p.error {
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(red(), format!("{} {e}", icons::X_CIRCLE));
            // A favorite that cannot be opened (#249).
            if let Some(path) = &p.gone
                && ui.small_button("Remove from favorites").clicked()
            {
                let path = path.clone();
                send(out, FmMsg::RemoveFavorite { id, side, path });
            }
        });
    }
    let filter = match side {
        Side::Local => d.local_filter.clone(),
        Side::Remote => d.remote_filter.clone(),
    };
    let has_up = p.archive.is_some()
        || (p.path != "/"
            && !(side == Side::Local && telepad_core::files::local_parent(&p.path).is_none()));
    if let Some(a) = &p.archive {
        archive_bar(ui, s, side, a, out);
    }
    // Own fill: the drop zone only highlights while something is dragged.
    let frame = egui::Frame::new()
        .inner_margin(2.0)
        .fill(ui.visuals().extreme_bg_color);
    // The status row keeps the bottom of the pane (#250); the list gets
    // what is above it and is clipped there, whatever it asks for.
    let status_h = ui.text_style_height(&egui::TextStyle::Body) + 2.0 * ui.spacing().item_spacing.y;
    let room = ui.available_rect_before_wrap();
    let bottom = room.bottom().max(room.top() + 3.0 * ROW + status_h);
    let status_rect = egui::Rect::from_min_max(
        egui::pos2(room.left(), bottom - status_h),
        egui::pos2(room.right(), bottom),
    );
    let list_rect = egui::Rect::from_min_max(room.min, egui::pos2(room.right(), status_rect.top()));
    let mut shown = 0;
    if let Some(b) = &p.busy {
        ui.scope_builder(egui::UiBuilder::new().max_rect(list_rect), |ui| {
            loading(ui, id, b, out);
        });
        ui.advance_cursor_after_rect(egui::Rect::from_min_max(room.min, status_rect.max));
        return;
    }
    let dropped = ui
        .scope_builder(egui::UiBuilder::new().max_rect(list_rect), |ui| {
            ui.set_clip_rect(list_rect.intersect(ui.clip_rect()));
            ui.dnd_drop_zone::<DragFiles, ()>(frame, |ui| {
                shown = table(
                    ui, s, d, shared, tables, side, &filter, has_up, marks, keys, out,
                );
            })
            .1
        })
        .inner;
    let layout = egui::Layout::left_to_right(egui::Align::Center);
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(status_rect).layout(layout),
        |ui| {
            ui.label(RichText::new(p.status_text(shown, d.selected(side))).weak());
            if let Some(sp) = p.space {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let t = format!("{} free of {}", human_size(sp.free), human_size(sp.total));
                    ui.add(egui::Label::new(RichText::new(t).weak()).truncate());
                });
            }
        },
    );
    ui.advance_cursor_after_rect(egui::Rect::from_min_max(room.min, status_rect.max));
    if let Some(drag) = dropped
        && drag.window == id
        && drag.from == other(side)
    {
        dropped_on(&ui.ctx().clone(), d, &drag, side, None, out);
    }
    if ui.rect_contains_pointer(half)
        && let Some(paths) = take_os_drop(ui.ctx())
    {
        let into = None;
        let to = side;
        send(
            out,
            FmMsg::DropFiles {
                id,
                to,
                into,
                paths,
            },
        );
    }
}

/// Over a pane inside an archive (#258): where, and what can be done.
fn archive_bar(
    ui: &mut egui::Ui,
    s: &FileSession,
    side: Side,
    a: &telepad_app::files::InArchive,
    out: &mut Vec<Msg>,
) {
    let id = s.id;
    let other_name = if side == Side::Local { "right" } else { "left" };
    egui::Frame::new()
        .fill(ui.visuals().faint_bg_color)
        .inner_margin(egui::Margin::symmetric(6, 3))
        .corner_radius(3.0)
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let at = if a.inside.is_empty() {
                    String::new()
                } else {
                    format!(" › {}", a.inside.replace('/', " › "))
                };
                ui.label(RichText::new(format!("{} {}{at}", icons::STACK, a.name)).strong())
                    .on_hover_text(format!(
                        "{} archive, read-only; {} entries",
                        a.index.format.label(),
                        a.index.items.len()
                    ));
                ui.label(RichText::new("read-only").weak().small());
                let to_other = format!("Extract to the {other_name} pane");
                for (label, to) in [
                    ("Extract here", ExtractTo::Here),
                    (
                        to_other.as_str(),
                        ExtractTo::Folder(other(side), s.pane(other(side)).path.clone()),
                    ),
                    ("Extract to…", ExtractTo::Pick),
                ] {
                    if ui
                        .button(label)
                        .on_hover_text(
                            "The selected items, or everything shown when nothing is selected",
                        )
                        .clicked()
                    {
                        send(out, FmMsg::ArchiveExtract { id, side, to });
                    }
                }
                if ui
                    .button(il(icons::X, "Close"))
                    .on_hover_text("Back to the folder (Backspace at the top)")
                    .clicked()
                {
                    send(out, FmMsg::ArchiveClose { id, side });
                }
            });
        });
}

/// The loading screen of a pane while an archive is worked on (#258).
fn loading(ui: &mut egui::Ui, id: u64, b: &telepad_app::files::Busy, out: &mut Vec<Msg>) {
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() / 2.0 - 50.0).max(8.0));
        ui.label(RichText::new(&b.what).strong());
        ui.add_space(6.0);
        match b.total.filter(|t| *t > 0) {
            Some(t) => {
                let f = b.done as f32 / t as f32;
                ui.add(
                    egui::ProgressBar::new(f.clamp(0.0, 1.0))
                        .desired_width(260.0)
                        .show_percentage(),
                );
                ui.label(
                    RichText::new(format!("{} of {}", human_size(b.done), human_size(t))).weak(),
                );
            }
            None => {
                ui.spinner();
                if b.done > 0 {
                    ui.label(RichText::new(human_size(b.done)).weak());
                }
            }
        }
        ui.add_space(6.0);
        if ui.button(il(icons::STOP, "Cancel")).clicked() {
            send(out, FmMsg::ArchiveCancel { id });
        }
        ui.label(
            RichText::new("The rest of Telepad can be used meanwhile.")
                .weak()
                .small(),
        );
    });
}

/// Archive items of a row's menu: open, extract, compress (#258).
fn archive_menu(
    ui: &mut egui::Ui,
    s: &FileSession,
    d: &FileDraft,
    side: Side,
    e: &Entry,
    out: &mut Vec<Msg>,
) {
    let id = s.id;
    let why = telepad_app::files::archive_blocked(s, side);
    let other_name = if side == Side::Local { "right" } else { "left" };
    let mut item = |ui: &mut egui::Ui, text: String, msg: FmMsg| {
        let r = ui.add_enabled(why.is_none(), egui::Button::new(text));
        if let Some(w) = why {
            r.on_disabled_hover_text(w);
        } else if r.clicked() {
            send(out, msg);
            ui.close();
        }
    };
    ui.separator();
    let in_archive = s.pane(side).archive.is_some();
    let one_file = !in_archive && e.kind == Kind::File && d.selected(side).len() <= 1;
    if in_archive || one_file {
        if one_file {
            let name = e.name.clone();
            item(
                ui,
                il(icons::STACK, "Open as folder"),
                FmMsg::ArchiveOpen { id, side, name },
            );
        }
        let here = ExtractTo::Here;
        item(
            ui,
            il(icons::ARROW_LINE_DOWN, "Extract here"),
            FmMsg::ArchiveExtract { id, side, to: here },
        );
        let to = ExtractTo::Folder(other(side), s.pane(other(side)).path.clone());
        let label = format!("Extract to the {other_name} pane");
        item(
            ui,
            il(icons::ARROW_RIGHT, &label),
            FmMsg::ArchiveExtract { id, side, to },
        );
        let pick = ExtractTo::Pick;
        item(
            ui,
            il(icons::FOLDER_OPEN, "Extract to…"),
            FmMsg::ArchiveExtract { id, side, to: pick },
        );
    }
    if !in_archive {
        item(
            ui,
            il(icons::ARROW_LINE_UP, "Compress…"),
            FmMsg::CompressAsk { id, side },
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn table(
    ui: &mut egui::Ui,
    s: &FileSession,
    d: &mut FileDraft,
    shared: &Shared,
    tables: &mut std::collections::BTreeMap<String, telepad_app::grid::TableState>,
    side: Side,
    filter: &str,
    has_up: bool,
    marks: Option<&Marks>,
    keys: Option<Instant>,
    out: &mut Vec<Msg>,
) -> usize {
    use crate::table::{self, Col as TCol, Controlled, Ev, Kind as TKind, Spec};
    let id = s.id;
    let p: &Pane = s.pane(side);
    let ci = cfg!(windows) || s.host.is_local();
    let remote = side == Side::Remote && !s.host.is_local();
    let icons = p.look.mode == ViewMode::Icons;
    let cols_on: Vec<SortCol> = [
        SortCol::Name,
        SortCol::Size,
        SortCol::Modified,
        SortCol::Permissions,
        SortCol::Owner,
    ]
    .into_iter()
    .filter(|c| (*c != SortCol::Owner || remote) && !p.look.hidden.contains(c))
    .collect();
    let cols: Vec<TCol> = (cols_on.iter().enumerate())
        .map(|(i, c)| {
            // The last column fills the pane, so a click anywhere on a row
            // hits it (#130).
            let (w, least) = match c {
                SortCol::Name => (190.0, 100.0),
                SortCol::Size => (70.0, 30.0),
                SortCol::Modified => (108.0, 30.0),
                SortCol::Permissions => (76.0, 30.0),
                SortCol::Owner => (60.0, 60.0),
            };
            let col = if i + 1 == cols_on.len() {
                Column::remainder().at_least(w)
            } else {
                Column::initial(w).at_least(least)
            };
            TCol::new(c.title()).width(col.clip(true))
        })
        .collect();
    let key = format!("files:{id}:{side:?}:{}", s.shown_tab_id(side));
    let st = tables.entry(key).or_default();
    if st.filters.len() != cols.len() {
        // Other columns than before: their boxes start empty.
        st.filters = vec![String::new(); cols.len()];
    }
    let no_filters = vec![String::new(); cols.len()];
    let hide = marks.filter(|_| d.hide_same);
    let same =
        |e: &Entry| hide.is_some_and(|m| m.get(&compare::key(&e.name, ci)) == Some(&Diff::Same));
    let key = file_view::BaseKey {
        path: p.path.clone(),
        rev: p.rev,
        at: (p.entries.as_ptr() as usize, p.entries.len()),
        hidden: d.show_hidden,
        filter: filter.to_string(),
        look: p.look.clone(),
        cols: cols_on.clone(),
        frame: hide.map_or(0, |_| ui.ctx().cumulative_frame_nr()),
    };
    // The icons view has no boxes to see the filters in.
    let boxes = if icons { &no_filters } else { &st.filters };
    let (all, fresh) = file_view::prepare(ui, s, d, side, key, boxes, has_up, &|e| !same(e));
    let (rows, cells) = (&all.base.rows, &all.base.cells);
    // As drawn, for the keys: with the `..` row.
    if fresh || !d.order.contains_key(&side) {
        d.order.insert(side, all.drawn.clone());
    }
    let drawn: Vec<&str> = all.drawn.iter().map(String::as_str).collect();
    let order = &drawn[usize::from(has_up).min(drawn.len())..];
    let list = ui.interact(
        ui.max_rect(),
        list_id(id, side),
        egui::Sense::focusable_noninteractive(),
    );
    list.widget_info(|| {
        let at = d.cursor.get(&side).map_or("", |(n, _)| n.as_str());
        egui::WidgetInfo::labeled(egui::Role::List, true, format!("Files {} {at}", p.path))
    });
    if list.has_focus() {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                list.id,
                egui::EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                },
            );
        });
    }
    if let Some(now) = keys {
        list_keys(ui, s, d, side, &drawn, &mut st.filters, now, out);
    }
    let at = d.cursor.get_mut(&side).and_then(|(n, was)| {
        let i = drawn.iter().position(|x| x == n)?;
        *was = i;
        all.at.get(i).copied()
    });
    let scroll = at.filter(|_| d.scroll_to == Some(side));
    if scroll.is_some() {
        d.scroll_to = None;
    }
    let src = &all.src;
    let text = |r: usize, c: usize| (cells.get(r)).map_or_else(String::new, |v| v[c].clone());
    let sort = cols_on.iter().position(|c| *c == p.look.sort).map(|i| {
        (
            i,
            if p.look.descending {
                telepad_app::grid::Dir::Desc
            } else {
                telepad_app::grid::Dir::Asc
            },
        )
    });
    let side_name = match side {
        Side::Local => "This computer".to_string(),
        Side::Remote => s.host.alias.clone(),
    };
    let title = format!("Files {side_name} {}", p.path);
    let selected_names = d.selected(side).clone();
    let parent_sel = d.parent_selected.contains(&side);
    let is_sel = |r: usize| {
        if r == UP {
            parent_sel
        } else {
            (rows.get(r)).is_some_and(|e| selected_names.contains(&e.name))
        }
    };
    let spec = Spec::new(("files-table", id, side), &title, &cols)
        .kind(TKind::Fill)
        .row_h(ROW)
        .drag()
        .scroll_to(scroll)
        .selected_set(&is_sel);
    // Cut items look faded until they are pasted.
    let cut: std::collections::HashSet<&str> = shared
        .clip
        .filter(|c| c.cut && c.alias == place_key(s, side))
        .map(|c| c.sources.iter().map(|(p, _)| p.as_str()).collect())
        .unwrap_or_default();
    let is_cut = |e: &Entry| {
        !cut.is_empty()
            && cut.contains(telepad_app::files::join(s.local_side(side), &p.path, &e.name).as_str())
    };
    let hits = if icons {
        // As the names in the details view: cut and hidden ones faded,
        // compared ones in the colour of their mark.
        let weak = ui.visuals().weak_text_color();
        let colour = |e: &Entry| {
            let mark = marks.and_then(|m| m.get(&compare::key(&e.name, ci)));
            mark.map(|m| mark_style(*m, side).1)
                .or_else(|| (e.hidden || is_cut(e)).then_some(weak))
        };
        file_view::icons_view(
            ui,
            s,
            d,
            shared.places,
            side,
            &all,
            scroll,
            &is_sel,
            &colour,
            &mut |ui, row, d, out| row_menu(ui, s, d, side, rows, row, order, out),
            out,
        )
    } else {
        let mut filters = std::mem::take(&mut st.filters);
        let o = table::controlled(
            ui,
            &spec,
            Controlled {
                sort,
                filters: Some(&mut filters[..]),
                rows: src,
                text: &text,
                all: None,
            },
            &mut |ui, ev| match ev {
                Ev::Cell { row: UP, col } => {
                    if col == 0 {
                        cell(ui, format!("{} ..", icons::FOLDER));
                    }
                }
                Ev::Cell { row, col } if file_view::head(row).is_some() => {
                    if let Some(g) = file_view::head(row).filter(|_| col == 0) {
                        cell(ui, file_view::group_text(&all.groups[g]));
                    }
                }
                Ev::Cell { row, col } => {
                    let e = &rows[row];
                    match col {
                        0 => {
                            let icon = file_view::icon(e);
                            let mark = marks.and_then(|m| m.get(&compare::key(&e.name, ci)));
                            let mut t = RichText::new(format!("{icon} {}", e.name));
                            if e.hidden || is_cut(e) {
                                t = t.weak();
                            }
                            match mark {
                                Some(m) => {
                                    let (dot, colour) = mark_style(*m, side);
                                    cell(ui, RichText::new(dot).color(colour));
                                    let r = ui.add(
                                        egui::Label::new(t.color(colour))
                                            .truncate()
                                            .selectable(false),
                                    );
                                    r.on_hover_text(m.title());
                                }
                                None => cell(ui, t),
                            }
                        }
                        _ => match cols_on[col] {
                            SortCol::Modified | SortCol::Permissions => {
                                cell(ui, RichText::new(&cells[row][col]).monospace().small())
                            }
                            _ => cell(ui, cells[row][col].as_str()),
                        },
                    }
                }
                Ev::Menu { row, .. } if row < rows.len() => {
                    row_menu(ui, s, d, side, rows, row, order, out);
                }
                _ => {}
            },
        );
        st.filters = filters;
        if let Some(c) = o.sort
            && let Some(col) = cols_on.get(c)
        {
            send(
                out,
                FmMsg::Sort {
                    id,
                    side,
                    col: *col,
                },
            );
        }
        if let Some(fmt) = o.export {
            out.push(table::export_msg(&title, &cols, cells, &all.shown, fmt));
        }
        out.extend(o.msgs);
        let page = o.rows.len().saturating_sub(2).max(1);
        d.line.remove(&side);
        (o.rows, page)
    };
    let (hits, page) = hits;
    d.page_rows.insert(side, page);
    // The row the keys are on.
    if d.active == Some(side)
        && let Some(r) = at.and_then(|i| src.get(i))
        && let Some((_, resp)) = hits.iter().find(|(x, _)| x == r)
    {
        ui.painter().rect_stroke(
            resp.rect,
            2.0,
            egui::Stroke::new(1.0, ui.visuals().strong_text_color()),
            egui::StrokeKind::Inside,
        );
    }
    // One response per row: click (select), double-click (open), drag
    // (copy), right-click (menu).
    for (r, resp) in &hits {
        if let Some(g) = file_view::head(*r) {
            if resp.clicked() {
                d.active = Some(side);
                file_view::fold(d, side, &all.groups[g]);
            }
            continue;
        }
        // Onto a folder: into it.
        let folder = match *r {
            UP => Some(PARENT),
            r if rows[r].is_dir() => Some(rows[r].name.as_str()),
            _ => None,
        };
        if let Some(name) = folder {
            let mine = |g: &DragFiles| {
                g.window == id && !(g.from == side && g.names.iter().any(|n| n == name))
            };
            if resp
                .dnd_hover_payload::<DragFiles>()
                .is_some_and(|g| mine(&g))
            {
                let stroke = egui::Stroke::new(2.0, ui.visuals().selection.bg_fill);
                ui.painter()
                    .rect_stroke(resp.rect, 2.0, stroke, egui::StrokeKind::Inside);
                if let Some(g) = resp.dnd_release_payload::<DragFiles>() {
                    dropped_on(&resp.ctx, d, &g, side, Some(name.to_string()), out);
                }
            }
            if resp.contains_pointer()
                && let Some(paths) = take_os_drop(&resp.ctx)
            {
                let into = Some(name.to_string());
                let to = side;
                send(
                    out,
                    FmMsg::DropFiles {
                        id,
                        to,
                        into,
                        paths,
                    },
                );
            }
        }
        if *r == UP {
            if resp.double_clicked() {
                send(out, FmMsg::Up { id, side });
            } else if resp.clicked() {
                d.active = Some(side);
                d.click_parent(side);
            }
            continue;
        }
        let e = &rows[*r];
        let selected = d.selected(side).contains(&e.name);
        if resp.drag_started() {
            let names: Vec<String> = if selected {
                d.selected(side).iter().cloned().collect()
            } else {
                vec![e.name.clone()]
            };
            egui::DragAndDrop::set_payload(
                &resp.ctx,
                DragFiles {
                    window: id,
                    from: side,
                    names,
                    ask: resp.drag_started_by(egui::PointerButton::Secondary),
                },
            );
        }
        if resp.dragged() {
            resp.ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        // Middle click on a folder: a new tab behind the others.
        if resp.middle_clicked() && e.is_dir() {
            let path = Some(folder_path(s, side, &e.name));
            send(
                out,
                FmMsg::TabNew {
                    id,
                    side,
                    path,
                    show: false,
                },
            );
        }
        if resp.secondary_clicked() {
            if !selected {
                // Right-click acts on the row under the mouse.
                let sel = d.selected_mut(side);
                sel.clear();
                sel.insert(e.name.clone());
            }
            d.active = Some(side);
        }
        if resp.double_clicked() {
            d.active = Some(side);
            open_entry(s, side, e, out);
        } else if resp.clicked() {
            d.active = Some(side);
            let (ctrl, shift) = resp
                .ctx
                .input(|i| (i.modifiers.command || i.modifiers.ctrl, i.modifiers.shift));
            d.click_row(side, &e.name, order, ctrl, shift);
        }
    }
    all.shown.len()
}

/// The right-click menu of a file, in the details and the icons view.
#[allow(clippy::too_many_arguments)]
fn row_menu(
    ui: &mut egui::Ui,
    s: &FileSession,
    d: &mut FileDraft,
    side: Side,
    rows: &[Entry],
    row: usize,
    order: &[&str],
    out: &mut Vec<Msg>,
) {
    let id = s.id;
    let (copy, label) = match (side, s.host.is_local()) {
        (Side::Local, false) => (Side::Local, "Upload"),
        (Side::Remote, false) => (Side::Remote, "Download"),
        (Side::Local, true) => (Side::Local, "Copy to the right"),
        (Side::Remote, true) => (Side::Remote, "Copy to the left"),
    };
    if ui
        .button(il(
            if copy == Side::Local {
                icons::ARROW_RIGHT
            } else {
                icons::ARROW_LEFT
            },
            label,
        ))
        .clicked()
    {
        send(
            out,
            FmMsg::Copy {
                id,
                from: side,
                names: d.selected(side).iter().cloned().collect(),
            },
        );
        ui.close();
    }
    ui.separator();
    toolbar_menu(ui, s, d, side, out);
    ui.separator();
    clip_menu(ui, s, side, out);
    if ui
        .button(il(icons::FOLDERS, "Add to shelf (Ctrl+Shift+A)"))
        .clicked()
    {
        send(out, FmMsg::ShelfAdd { id, side });
        ui.close();
    }
    let folders = rows
        .iter()
        .any(|e| e.is_dir() && d.selected(side).contains(&e.name));
    if folders && ui.button(il(icons::GAUGE, "Calculate size")).clicked() {
        send(out, FmMsg::CalcSizes { id, side });
        ui.close();
    }
    archive_menu(ui, s, d, side, &rows[row], out);
    if ui
        .button(il(icons::DISKS, "Disk use of this folder"))
        .clicked()
    {
        send(out, FmMsg::UsageShow { id, side });
        ui.close();
    }
    if rows[row].is_dir()
        && ui
            .button(il(icons::BROWSERS, "Open in new tab (Ctrl+Enter)"))
            .clicked()
    {
        let path = Some(folder_path(s, side, &rows[row].name));
        send(
            out,
            FmMsg::TabNew {
                id,
                side,
                path,
                show: true,
            },
        );
        ui.close();
    }
    if ui.button(il(icons::PLUS, "New tab (Ctrl+T)")).clicked() {
        let path = None;
        send(
            out,
            FmMsg::TabNew {
                id,
                side,
                path,
                show: true,
            },
        );
        ui.close();
    }
    if rows[row].is_dir() && ui.button(il(icons::STAR, "Add to favorites")).clicked() {
        let name = &rows[row].name;
        let path = telepad_app::files::join(s.local_side(side), &s.pane(side).path, name);
        send(out, FmMsg::AddFavorite { id, side, path });
        ui.close();
    }
    ui.separator();
    if ui.button("Select all").clicked() {
        d.select_all(side, order);
        ui.close();
    }
    if ui.button("Invert selection").clicked() {
        d.invert(side, order);
        ui.close();
    }
}

/// Text in a file-list cell: not selectable and not clickable itself, so the
/// row under it takes the click and the pointer stays an arrow (#130).
fn cell(ui: &mut egui::Ui, t: impl Into<egui::WidgetText>) {
    ui.add(egui::Label::new(t).truncate().selectable(false));
}

fn queue(
    ui: &mut egui::Ui,
    s: &FileSession,
    d: &mut FileDraft,
    shelf: &[ShelfItem],
    tables: &mut std::collections::BTreeMap<String, telepad_app::grid::TableState>,
    out: &mut Vec<Msg>,
    now: Instant,
) {
    let id = s.id;
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        let ready = s.status == Status::Ready;
        let up: Vec<String> = d.selected_local.iter().cloned().collect();
        let down: Vec<String> = d.selected_remote.iter().cloned().collect();
        let both_local = s.host.is_local();
        let (up_text, up_tip, down_text, down_tip) = if both_local {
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
        if ui
            .add_enabled(
                ready && !up.is_empty(),
                egui::Button::new(il(icons::ARROW_RIGHT, up_text)),
            )
            .on_hover_text(up_tip)
            .clicked()
        {
            send(
                out,
                FmMsg::Copy {
                    id,
                    from: Side::Local,
                    names: up,
                },
            );
        }
        if ui
            .add_enabled(
                ready && !down.is_empty(),
                egui::Button::new(il(icons::ARROW_LEFT, down_text)),
            )
            .on_hover_text(down_tip)
            .clicked()
        {
            send(
                out,
                FmMsg::Copy {
                    id,
                    from: Side::Remote,
                    names: down,
                },
            );
        }
        ui.separator();
        let transfers = !d.show_history && !d.show_shelf && !d.show_search && !d.show_usage;
        if crate::widgets::tab(ui, transfers, "Transfers").clicked() {
            d.show_history = false;
            d.show_shelf = false;
            d.show_search = false;
            d.show_usage = false;
        }
        if crate::widgets::tab(ui, d.show_history, format!("History ({})", s.history.len()))
            .on_hover_text(
                "Every transfer and file operation on this host, also from earlier sessions",
            )
            .clicked()
        {
            d.show_history = true;
            d.show_shelf = false;
            d.show_search = false;
            d.show_usage = false;
        }
        if crate::widgets::tab(ui, d.show_shelf, format!("Shelf ({})", shelf.len()))
            .on_hover_text(
                "Files and folders collected from several folders and computers (Ctrl+Shift+A)",
            )
            .clicked()
        {
            d.show_shelf = true;
            d.show_history = false;
            d.show_search = false;
            d.show_usage = false;
        }
        let n = s.search.as_ref().map_or(0, |v| v.hits.len());
        if crate::widgets::tab(ui, d.show_search, format!("Search ({n})"))
            .on_hover_text("Search below a pane's folder (Ctrl+Shift+F in the pane)")
            .clicked()
        {
            let side = d.active.unwrap_or(Side::Local);
            send(out, FmMsg::SearchShow { id, side });
        }
        if crate::widgets::tab(ui, d.show_usage, "Disk use")
            .on_hover_text("What takes the room below a pane's folder, largest first")
            .clicked()
        {
            let side = d.active.unwrap_or(Side::Local);
            send(out, FmMsg::UsageShow { id, side });
        }
        if transfers
            && s.transfers.iter().any(|t| t.state.finished())
            && ui.small_button("Clear finished").clicked()
        {
            send(out, FmMsg::ClearFinished(id));
        }
    });
    if d.show_shelf {
        shelf_view(ui, s, shelf, tables, out);
        return;
    }
    if d.show_search {
        search_view(ui, s, d, tables, out, now);
        return;
    }
    if d.show_usage {
        usage_view(ui, s, tables, out);
        return;
    }
    if d.show_history {
        history_view(ui, s, d, tables, out);
        return;
    }
    egui::ScrollArea::vertical()
        .id_salt(("files-queue-scroll", id))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if s.transfers.is_empty() {
                let hint = if s.host.is_local() {
                    "Select files and click Copy to right / Copy to left, press F5, or drag them to the other side."
                } else {
                    "Select files and click Upload / Download, press F5, or drag them to the other side."
                };
                ui.label(RichText::new(hint).weak());
            }
            total(ui, s, out, now);
            for t in s.transfers.iter().rev() {
                ui.horizontal_wrapped(|ui| {
                    let icon = match t.direction {
                        Direction::Upload => icons::ARROW_RIGHT,
                        Direction::Download => icons::ARROW_LEFT,
                    };
                    ui.label(RichText::new(format!("{icon} {}", t.title)).monospace())
                        .on_hover_text(&t.dest);
                    if t.rsync {
                        ui.label(RichText::new("rsync").weak().small());
                    }
                    let state = match &t.state {
                        TState::Planning => "listing…".to_string(),
                        TState::Asking => "waiting for your answer".to_string(),
                        TState::Previewed(_) => "dry run done".to_string(),
                        TState::Queued => "waiting for the large copy before it".to_string(),
                        TState::Running if t.paused => "paused".to_string(),
                        TState::Running => String::new(),
                        TState::Done { copied, skipped, failed } => {
                            let mv = t.between.as_ref().is_some_and(|b| b.job.mv);
                            let did = if mv { "moved" } else { "copied" };
                            format!("done: {copied} {did}, {skipped} skipped, {failed} failed")
                        }
                        TState::Failed(e) => format!("failed: {e}"),
                        TState::Cancelled => "cancelled".to_string(),
                    };
                    let color = match &t.state {
                        TState::Failed(_) => red(),
                        TState::Done { failed, .. } if *failed > 0 => red(),
                        TState::Done { .. } => green(),
                        _ => ui.visuals().text_color(),
                    };
                    if !state.is_empty() {
                        ui.colored_label(color, state);
                    }
                    if matches!(t.state, TState::Planning | TState::Queued | TState::Running | TState::Asking | TState::Previewed(_))
                        && ui.small_button(il(icons::STOP, "Cancel")).clicked()
                    {
                        send(out, FmMsg::Cancel { id, transfer: t.id });
                    }
                    if t.state == TState::Running {
                        let (icon, label, on) = if t.paused {
                            (icons::PLAY, "Resume", false)
                        } else {
                            (icons::PAUSE, "Pause", true)
                        };
                        let why = pause_blocked(s, t);
                        let r = ui.add_enabled(why.is_none(), egui::Button::new(il(icon, label)).small());
                        if r.on_disabled_hover_text(why.unwrap_or("")).clicked() {
                            send(out, FmMsg::Pause { id, transfer: t.id, on });
                        }
                    }
                    if t.state == TState::Queued {
                        let hint = "Large copies of a window run one after the other; small ones go ahead";
                        for (label, up) in [("Sooner", true), ("Later", false)] {
                            if ui.small_button(label).on_hover_text(hint).clicked() {
                                send(out, FmMsg::QueueMove { id, transfer: t.id, up });
                            }
                        }
                    }
                    if t.can_retry() {
                        let why = retry_blocked(s, t.id);
                        let r = ui.add_enabled(why.is_none(), egui::Button::new(il(icons::REFRESH, "Retry")).small());
                        let r = r
                            .on_hover_text("Copies only what is missing; a file that stopped half way goes on when its source is unchanged")
                            .on_disabled_hover_text(why.unwrap_or(""));
                        if r.clicked() {
                            send(out, FmMsg::RetryTransfer { id, transfer: t.id });
                        }
                    }
                    if let Some(n) = t.verified {
                        ui.label(RichText::new(format!("{n} file(s) verified")).weak().small());
                    }
                });
                if t.state == TState::Running {
                    let frac = if t.bytes_total > 0 {
                        (t.bytes_done as f32 / t.bytes_total as f32).min(1.0)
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
                    let current = match all && t.opts.verify && !t.items.is_empty() {
                        true => "verifying…",
                        false => t.current.as_str(),
                    };
                    ui.add(
                        egui::ProgressBar::new(frac)
                            .desired_width(ui.available_width().min(700.0))
                            .text(format!(
                                "{} of {}{speed}{left} · {current}",
                                human_size(t.bytes_done),
                                human_size(t.bytes_total),
                            )),
                    );
                }
                if let TState::Previewed(list) = &t.state {
                    ui.label(format!("rsync would change {} path(s):", list.len()));
                    for l in list.iter().take(12) {
                        ui.label(RichText::new(format!("  {l}")).monospace().small());
                    }
                    if list.len() > 12 {
                        ui.label(RichText::new(format!("  … and {} more", list.len() - 12)).weak().small());
                    }
                    if ui.button(il(icons::PLAY, "Run rsync")).clicked() {
                        send(out, FmMsg::RsyncRun { id, transfer: t.id });
                    }
                }
                if !t.errors.is_empty() {
                    egui::CollapsingHeader::new(RichText::new(format!("{} error(s)", t.errors.len())).color(red()))
                        .id_salt(("files-errors", id, t.id))
                        .show(ui, |ui| {
                            for e in &t.errors {
                                ui.label(RichText::new(e).monospace().small());
                            }
                        });
                }
                ui.separator();
            }
        });
}

/// The overwrite question (#256): every file that exists, a choice each and
/// one for all.
fn ask(
    ui: &mut egui::Ui,
    s: &FileSession,
    tables: &mut std::collections::BTreeMap<String, telepad_app::grid::TableState>,
    out: &mut Vec<Msg>,
) {
    use crate::table::{self, Col as TCol, Ev, Kind as TKind, Spec};
    let id = s.id;
    let Some(a) = &s.ask else {
        return;
    };
    let Some(t) = s.transfer(a.transfer) else {
        return;
    };
    let choice = |i: usize| t.decisions.get(&i).copied().unwrap_or(Decision::Skip);
    let modal = egui::Modal::new(egui::Id::unique(("files-ask", id))).show(ui.ctx(), |ui| {
        ui.set_width(860.0f32.min(ui.ctx().content_rect().width() - 40.0));
        let n = a.conflicts.len();
        ui.heading(il(icons::WARNING, &format!("{n} file(s) exist already")));
        ui.label(RichText::new(&t.title).monospace().weak());
        ui.horizontal_wrapped(|ui| {
            ui.label("For all of them");
            for dec in Decision::ALL {
                let all = a.conflicts.iter().all(|&i| choice(i) == dec);
                let r = ui.radio(all, dec.title()).on_hover_text(decision_hint(dec));
                if r.clicked() {
                    send(out, FmMsg::AskAll { id, decision: dec });
                }
            }
        });
        let cells: Vec<Vec<String>> = (a.conflicts.iter())
            .map(|&i| {
                let it = &t.items[i];
                let (size, mtime) = it.exists.unwrap_or_default();
                vec![
                    it.label.clone(),
                    human_size(it.size),
                    time_text(it.mtime),
                    human_size(size),
                    time_text(mtime),
                    choice(i).title().to_string(),
                ]
            })
            .collect();
        let cols = [
            TCol::new("File").initial(240.0),
            TCol::new("New size"),
            TCol::new("New modified (UTC)"),
            TCol::new("Existing size"),
            TCol::new("Existing modified (UTC)"),
            TCol::new("Do").initial(120.0),
        ];
        let spec = Spec::new(("files-ask-table", id), "Existing files", &cols)
            .kind(TKind::Fill)
            .row_h(ROW + 4.0);
        let h = (ui.ctx().content_rect().height() * 0.4).clamp(140.0, 380.0);
        ui.allocate_ui(egui::vec2(ui.available_width(), h), |ui| {
            let st = table::state_in(tables, format!("files-ask:{id}"));
            let o = table::show(ui, &spec, st, &cells, |ui, ev| {
                let Ev::Cell { row, col } = ev else {
                    return;
                };
                let i = a.conflicts[row];
                if col != 5 {
                    cell(ui, &cells[row][col]);
                    return;
                }
                let mut decision = choice(i);
                egui::ComboBox::from_id_salt(("files-ask-row", id, i))
                    .selected_text(decision.title())
                    .width(100.0)
                    .show_ui(ui, |ui| {
                        for x in Decision::ALL {
                            ui.selectable_value(&mut decision, x, x.title())
                                .on_hover_text(decision_hint(x));
                        }
                    });
                if decision != choice(i) {
                    let item = i;
                    send(out, FmMsg::AskRow { id, item, decision });
                }
            });
            out.extend(o.msgs);
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let over = (a.conflicts.iter()).any(|&i| choice(i) == Decision::Overwrite);
            let act = if over { Act::Danger } else { Act::Add };
            if act_button(ui, true, act, &il(icons::PLAY, "Start")).clicked() {
                send(out, FmMsg::AskStart(id));
            }
            if ui.button("Cancel transfer").clicked() {
                send(out, FmMsg::AskCancel(id));
            }
        });
    });
    if modal.should_close() {
        send(out, FmMsg::AskCancel(id));
    }
}

fn decision_hint(d: Decision) -> &'static str {
    match d {
        Decision::Overwrite => "Replace the existing file",
        Decision::Skip => "Leave the existing file, do not copy this one",
        Decision::NewerOnly => "Replace the existing file only when the new one is newer",
        Decision::KeepBoth => "Copy it beside the existing one as name (2).ext",
    }
}

/// `1:05`, `2:03:10`.
fn clock(d: std::time::Duration) -> String {
    let s = d.as_secs();
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

/// All transfers of the window together (#256): bytes, time left, Pause all.
fn total(ui: &mut egui::Ui, s: &FileSession, out: &mut Vec<Msg>, now: Instant) {
    let id = s.id;
    let on: Vec<_> = (s.transfers.iter())
        .filter(|t| matches!(t.state, TState::Running | TState::Queued))
        .collect();
    if on.is_empty() {
        return;
    }
    let running = |paused: bool| {
        (on.iter())
            .filter(|t| t.state == TState::Running && pause_blocked(s, t).is_none())
            .any(|t| t.paused == paused)
    };
    ui.horizontal_wrapped(|ui| {
        if on.len() > 1 {
            let done: u64 = on.iter().map(|t| t.bytes_done.min(t.bytes_total)).sum();
            let all: u64 = on.iter().map(|t| t.bytes_total).sum();
            let speed: f64 = (on.iter())
                .filter(|t| t.state == TState::Running && !t.paused)
                .filter_map(|t| t.speed(now))
                .sum();
            let left = (speed > 1.0)
                .then(|| std::time::Duration::from_secs_f64((all - done) as f64 / speed))
                .map(|d| format!(" · {} left", clock(d)))
                .unwrap_or_default();
            let frac = if all > 0 {
                done as f32 / all as f32
            } else {
                0.0
            };
            ui.add(
                egui::ProgressBar::new(frac)
                    .desired_width((ui.available_width() - 200.0).clamp(120.0, 500.0))
                    .text(format!(
                        "{} transfers: {} of {}{left}",
                        on.len(),
                        human_size(done),
                        human_size(all)
                    )),
            );
        }
        if running(false) && ui.small_button(il(icons::PAUSE, "Pause all")).clicked() {
            send(out, FmMsg::PauseAll { id, on: true });
        }
        if running(true) && ui.small_button(il(icons::PLAY, "Resume all")).clicked() {
            send(out, FmMsg::PauseAll { id, on: false });
        }
    });
    ui.separator();
}

/// The operations of one pane: (op, icon, label, hint).
/// Colour of an operation's button (#76); `None` = neutral.
fn op_act(op: OpKind) -> Option<Act> {
    match op {
        OpKind::NewFolder | OpKind::NewFile => Some(Act::Add),
        OpKind::Edit | OpKind::Rename => Some(Act::Edit),
        OpKind::Delete => Some(Act::Danger),
        _ => None,
    }
}

fn ops_for(side: Side) -> Vec<(OpKind, &'static str, &'static str, &'static str)> {
    let mut v = vec![
        (
            OpKind::Edit,
            icons::CODE,
            "Edit",
            "Open in the editor (F4, or double-click)",
        ),
        (OpKind::NewFolder, icons::PLUS, "Folder", "New folder (F7)"),
        (OpKind::NewFile, icons::PLUS, "File", "New empty file"),
        (
            OpKind::Rename,
            icons::EDIT,
            "Rename",
            "Rename (F2); several items by rule",
        ),
        (
            OpKind::Delete,
            icons::TRASH,
            "Delete",
            "Delete the selected items (Del); Shift+Del: for good",
        ),
        (
            OpKind::Properties,
            icons::INFO,
            "Properties",
            "Size, dates, permissions, owner",
        ),
    ];
    if side == Side::Remote {
        v.push((
            OpKind::Permissions,
            icons::LOCK,
            "Permissions",
            "Change permissions (chmod)",
        ));
    }
    v
}

fn toolbar(ui: &mut egui::Ui, s: &FileSession, d: &FileDraft, side: Side, out: &mut Vec<Msg>) {
    let id = s.id;
    let n = d.selected(side).len();
    for (op, icon, label, hint) in ops_for(side) {
        let why = op_blocked(s, n, side, op);
        let r = match op_act(op) {
            Some(k) => act_small(ui, why.is_none(), k, &il(icon, label)),
            None => ui.add_enabled(why.is_none(), egui::Button::new(il(icon, label)).small()),
        };
        let r = match why {
            Some(w) => r.on_disabled_hover_text(w),
            None => r.on_hover_text(hint),
        };
        if r.clicked() {
            send(out, FmMsg::Ask { id, side, op });
        }
    }
    let why = relocate_blocked(s, side);
    let r = ui.add_enabled(
        why.is_none(),
        egui::Button::new(il(icons::IMPORT, "Paste")).small(),
    );
    let r = match why {
        Some(w) => r.on_disabled_hover_text(w),
        None => r.on_hover_text("Paste copied or cut files into this folder (Ctrl+V)"),
    };
    if r.clicked() {
        send(out, FmMsg::Paste { id, side });
    }
    if ui
        .small_button(il(icons::COPY, "Path"))
        .on_hover_text("Copy the full path of the selection (or of this folder)")
        .clicked()
    {
        send(out, FmMsg::CopyPath { id, side });
    }
}

fn toolbar_menu(ui: &mut egui::Ui, s: &FileSession, d: &FileDraft, side: Side, out: &mut Vec<Msg>) {
    let id = s.id;
    let n = d.selected(side).len();
    for (op, icon, _, hint) in ops_for(side) {
        let why = op_blocked(s, n, side, op);
        let text = match op_act(op) {
            Some(k) => act_text(k, &il(icon, hint)),
            None => RichText::new(il(icon, hint)),
        };
        let r = ui.add_enabled(why.is_none(), egui::Button::new(text));
        let r = match why {
            Some(w) => r.on_disabled_hover_text(w),
            None => r,
        };
        if r.clicked() {
            send(out, FmMsg::Ask { id, side, op });
            ui.close();
        }
    }
    if ui.button(il(icons::COPY, "Copy path")).clicked() {
        send(out, FmMsg::CopyPath { id, side });
        ui.close();
    }
}

/// Cut, Copy, Paste, Duplicate and Move of the right-click menu (#254).
fn clip_menu(ui: &mut egui::Ui, s: &FileSession, side: Side, out: &mut Vec<Msg>) {
    let id = s.id;
    let to = other(side);
    let why = relocate_blocked(s, side);
    let there = why.or_else(|| relocate_blocked(s, to));
    let right = to == Side::Remote;
    let (arrow, there_text) = if right {
        (icons::ARROW_RIGHT, "Move to the right (Shift+F5)")
    } else {
        (icons::ARROW_LEFT, "Move to the left (Shift+F5)")
    };
    for (n, (icon, text, why)) in [
        (icons::MINUS, "Cut (Ctrl+X)", why),
        (icons::COPY, "Copy (Ctrl+C)", why),
        (icons::IMPORT, "Paste into this folder (Ctrl+V)", why),
        (icons::CLONE, "Duplicate (Ctrl+D)", why),
        (arrow, there_text, there),
        (icons::FOLDER, "Move to new folder…", why),
    ]
    .into_iter()
    .enumerate()
    {
        let r = ui.add_enabled(why.is_none(), egui::Button::new(il(icon, text)));
        let r = match why {
            Some(w) => r.on_disabled_hover_text(w),
            None => r,
        };
        if !r.clicked() {
            continue;
        }
        let msg = match n {
            0 | 1 => FmMsg::Clip {
                id,
                side,
                cut: n == 0,
            },
            2 => FmMsg::Paste { id, side },
            3 => FmMsg::Duplicate { id, side },
            4 => FmMsg::MoveOver { id, side },
            _ => FmMsg::Ask {
                id,
                side,
                op: OpKind::MoveToNew,
            },
        };
        send(out, msg);
        ui.close();
    }
}

fn where_text(s: &FileSession, side: Side) -> String {
    match side {
        Side::Remote if !s.host.is_local() => s.host.alias.clone(),
        _ => "this computer".into(),
    }
}

fn measure_text(m: &Measure) -> String {
    let more = if m.partial { "at least " } else { "" };
    // `dirs` counts the folder itself.
    match m.dirs {
        0 => human_size(m.bytes),
        1 => format!("{more}{} in {} file(s)", human_size(m.bytes), m.files),
        n => format!(
            "{more}{} in {} file(s) and {} subfolder(s)",
            human_size(m.bytes),
            m.files,
            n - 1
        ),
    }
}

/// Mode checkboxes (owner / group / others × read / write / execute).
fn mode_grid(ui: &mut egui::Ui, id: u64, d: &mut FileDraft) {
    let mut mode = parse_mode(&d.mode_text).unwrap_or(d.mode);
    let before = mode;
    egui::Grid::new(("files-mode", id))
        .num_columns(4)
        .spacing([18.0, 4.0])
        .show(ui, |ui| {
            ui.label("");
            ui.strong("Read");
            ui.strong("Write");
            ui.strong("Execute");
            ui.end_row();
            for (who, shift) in [("Owner", 6), ("Group", 3), ("Others", 0)] {
                ui.label(who);
                for bit in [4u32, 2, 1] {
                    let b = bit << shift;
                    let mut on = mode & b != 0;
                    if ui.checkbox(&mut on, "").changed() {
                        mode = if on { mode | b } else { mode & !b };
                    }
                }
                ui.end_row();
            }
        });
    if mode != before {
        d.mode = mode;
        d.mode_text = format!("{mode:o}");
    }
}

/// New / Rename / Delete / Properties / Permissions dialog.
fn dialog(ui: &mut egui::Ui, s: &FileSession, d: &mut FileDraft, out: &mut Vec<Msg>) {
    let id = s.id;
    let Some(dl) = &s.dialog else {
        return;
    };
    // Its own window: a table and many fields.
    if matches!(dl.kind, DialogKind::BatchRename { .. }) {
        return;
    }
    let place = where_text(s, dl.side);
    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
    let modal = egui::Modal::new(egui::Id::unique(("files-dialog", id))).show(ui.ctx(), |ui| {
        ui.set_width(480.0);
        let mut ok = None;
        match &dl.kind {
            DialogKind::NewFolder
            | DialogKind::NewFile
            | DialogKind::Rename { .. }
            | DialogKind::MoveToNew { .. } => {
                let (title, button) = match &dl.kind {
                    DialogKind::MoveToNew { .. } => ("Move to new folder", "Move"),
                    DialogKind::NewFolder => ("New folder", "Create"),
                    DialogKind::NewFile => ("New file", "Create"),
                    _ => ("Rename", "Rename"),
                };
                ui.heading(title);
                ui.label(
                    RichText::new(format!("in {} on {place}", dl.dir))
                        .monospace()
                        .weak(),
                );
                if let DialogKind::Rename { from } = &dl.kind {
                    ui.label(format!("Old name: {from}"));
                }
                if let DialogKind::MoveToNew { items } = &dl.kind {
                    ui.label(format!("{} item(s) go into it", items.len()));
                }
                let r = ui.add(
                    egui::TextEdit::singleline(&mut d.name)
                        .hint_text("name")
                        .desired_width(f32::INFINITY),
                );
                if !r.has_focus() && !r.lost_focus() {
                    r.request_focus();
                }
                if r.lost_focus() && enter {
                    ok = Some(());
                }
                ok = ok.or(buttons(ui, dl.busy, button, false));
            }
            DialogKind::Delete { items, measure, forever, refused } => {
                let bin = telepad_core::files::trash::NAME;
                let n = items.len();
                let title = match (refused.is_empty(), *forever) {
                    (false, _) => format!("{n} item(s) cannot go to the {bin}"),
                    (_, true) => format!("Delete {n} item(s) for good?"),
                    _ => format!("Move {n} item(s) to the {bin}?"),
                };
                ui.heading(il(icons::TRASH, &title));
                ui.label(format!("in {} on {place}", dl.dir));
                egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                    egui::Grid::new(("files-del", id)).num_columns(2).spacing([16.0, 2.0]).show(ui, |ui| {
                        for (i, e) in items.iter().enumerate() {
                            let icon = if e.kind == Kind::Dir { icons::FOLDER } else { icons::INFO };
                            ui.label(RichText::new(format!("{icon} {}", e.name)).monospace());
                            match measure {
                                Some(Ok(m)) => ui.label(m.get(i).map(measure_text).unwrap_or_default()),
                                Some(Err(e)) => ui.colored_label(red(), e),
                                None => ui.spinner(),
                            };
                            ui.end_row();
                        }
                    });
                });
                if let Some(Ok(m)) = measure {
                    let files: u64 = m.iter().map(|x| x.files).sum();
                    let bytes: u64 = m.iter().map(|x| x.bytes).sum();
                    let more = if m.iter().any(|x| x.partial) { "at least " } else { "" };
                    ui.strong(format!("Total: {more}{files} file(s), {}", human_size(bytes)));
                }
                for line in refused {
                    ui.label(RichText::new(line).small());
                }
                if *forever {
                    let why = if s.local_side(dl.side) {
                        "They are deleted for good: this cannot be undone.".to_string()
                    } else {
                        format!("There is no recycle bin on {place}: this cannot be undone.")
                    };
                    ui.colored_label(red(), format!("{} {why}", icons::WARNING));
                } else if telepad_core::files::trash::CAN_RESTORE {
                    ui.label(RichText::new("Undo brings them back (Ctrl+Z).").weak());
                }
                let button = if *forever { "Delete for good" } else { "Delete" };
                ok = buttons(ui, dl.busy, button, true);
            }
            DialogKind::BatchRename { .. } => {}
            DialogKind::MoveFolders(r) => {
                ui.heading(format!("Move {} item(s)?", r.sources.len()));
                egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                    for (p, dir) in &r.sources {
                        let icon = if *dir { icons::FOLDER } else { icons::INFO };
                        ui.label(RichText::new(format!("{icon} {p}")).monospace());
                    }
                });
                let from = if r.from == telepad_core::config::LOCAL_ALIAS {
                    "this computer"
                } else {
                    &r.from
                };
                ui.label(format!("from {from}, folders with everything in them, to"));
                ui.label(RichText::new(format!("{} on {place}", r.dest)).monospace());
                ok = buttons(ui, dl.busy, "Move", false);
            }
            DialogKind::Properties { item, path, measure, sums, summing } => {
                ui.heading(il(icons::INFO, &item.name));
                ui.add(egui::Label::new(RichText::new(path).monospace()).wrap());
                egui::Grid::new(("files-props", id)).num_columns(2).spacing([16.0, 4.0]).show(ui, |ui| {
                    ui.label("Where");
                    ui.label(&place);
                    ui.end_row();
                    ui.label("Type");
                    ui.label(match (item.kind, item.link_dir) {
                        (Kind::Dir, _) => "Folder",
                        (Kind::Link, true) => "Link to a folder",
                        (Kind::Link, false) => "Link",
                        (Kind::File, _) => "File",
                        (Kind::Other, _) => "Other (device, socket, pipe)",
                    });
                    ui.end_row();
                    ui.label("Size");
                    match measure {
                        Some(Ok(m)) => ui.label(measure_text(m)),
                        Some(Err(e)) => ui.colored_label(red(), e),
                        None => ui.spinner(),
                    };
                    ui.end_row();
                    ui.label("Modified (UTC)");
                    ui.label(time_text(item.mtime));
                    ui.end_row();
                    if let Some(p) = item.perm {
                        ui.label("Permissions");
                        ui.label(RichText::new(format!("{} ({:o})", perm_text(Some(p)), p & 0o7777)).monospace());
                        ui.end_row();
                    }
                    if !item.owner.is_empty() {
                        ui.label("Owner");
                        ui.label(&item.owner);
                        ui.end_row();
                    }
                });
                if item.kind == Kind::File {
                    checksums(ui, id, sums.as_ref(), *summing, d, out);
                }
                if ui.button("Close").clicked() {
                    send(out, FmMsg::CloseDialog(id));
                }
            }
            DialogKind::Compress { items } => {
                ui.heading(il(icons::ARROW_LINE_UP, "Compress"));
                let names: Vec<&str> = items.iter().take(4).map(String::as_str).collect();
                let more = items.len().saturating_sub(4);
                let more = if more > 0 { format!(" and {more} more") } else { String::new() };
                ui.label(RichText::new(format!("{}{more} on {place}", names.join(", "))).monospace());
                ui.horizontal(|ui| {
                    ui.radio_value(&mut d.compress_tar, false, "zip");
                    ui.radio_value(&mut d.compress_tar, true, "tar.gz");
                });
                let ext = if d.compress_tar { ".tar.gz" } else { ".zip" };
                ui.horizontal(|ui| {
                    ui.label("Name");
                    let r = ui.add(egui::TextEdit::singleline(&mut d.name).desired_width(300.0));
                    if r.lost_focus() && enter {
                        send(out, FmMsg::Confirm(id));
                    }
                    ui.label(RichText::new(ext).weak());
                });
                ui.label(RichText::new("Written next to them through a .telepad-part file; links are left out and listed.").weak().small());
                ok = buttons(ui, dl.busy, "Compress", false);
            }
            DialogKind::ArchivePassword { name } => {
                ui.heading(il(icons::LOCK, "Password"));
                ui.label(format!("{name} is encrypted. Its password is used for this extraction only and never stored."));
                let r = ui.add(
                    egui::TextEdit::singleline(d.archive_password.expose_mut())
                        .password(true)
                        .desired_width(300.0),
                );
                r.request_focus();
                if r.lost_focus() && enter {
                    send(out, FmMsg::Confirm(id));
                }
                ok = buttons(ui, dl.busy, "Extract", false);
            }
            DialogKind::ArchiveExisting { existing, files, bytes } => {
                ui.heading(il(icons::WARNING, "Files exist"));
                ui.label(format!(
                    "{} of the {files} file(s) ({}) are in {} already:",
                    existing.len(),
                    human_size(*bytes),
                    dl.dir
                ));
                egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                    for n in existing.iter().take(200) {
                        ui.label(RichText::new(n).monospace().small());
                    }
                    if existing.len() > 200 {
                        ui.label(RichText::new(format!("and {} more", existing.len() - 200)).weak());
                    }
                });
                ui.horizontal(|ui| {
                    use telepad_core::files::archive::Decision;
                    for (label, dec) in [
                        ("Overwrite", Some(Decision::Overwrite)),
                        ("Skip them", Some(Decision::Skip)),
                        ("Newer only", Some(Decision::NewerOnly)),
                        ("Cancel", None),
                    ] {
                        if ui.button(label).clicked() {
                            send(out, FmMsg::ArchiveDecide { id, decision: dec });
                        }
                    }
                });
            }
            DialogKind::Permissions { items } => {
                ui.heading(il(icons::LOCK, "Permissions"));
                let names: Vec<&str> = items.iter().take(4).map(|e| e.name.as_str()).collect();
                let more = items.len().saturating_sub(4);
                ui.label(RichText::new(format!(
                    "{}{} on {place}",
                    names.join(", "),
                    if more > 0 { format!(" and {more} more") } else { String::new() }
                )).monospace());
                mode_grid(ui, id, d);
                ui.horizontal(|ui| {
                    ui.label("Octal");
                    ui.add(egui::TextEdit::singleline(&mut d.mode_text).desired_width(60.0).font(egui::TextStyle::Monospace));
                    if let Some(m) = parse_mode(&d.mode_text) {
                        ui.label(RichText::new(perm_text(Some(m))).monospace().weak());
                    }
                });
                if items.iter().any(|e| e.kind == Kind::Dir) {
                    ui.checkbox(&mut d.recursive, "Also everything inside the folders")
                        .on_hover_text("Folders inside get this mode plus x wherever r is set, so they stay openable. Files inside get its read / write bits; x only where they already had it; never setuid / setgid / sticky. Links are not changed.");
                }
                ui.label(RichText::new("Only what the login user owns can be changed (no sudo).").weak().small());
                ok = buttons(ui, dl.busy, "Apply", false);
            }
        }
        if let Some(e) = &dl.error {
            ui.colored_label(red(), format!("{} {e}", icons::X_CIRCLE));
        }
        if ok.is_some() {
            send(out, FmMsg::Confirm(id));
        }
    });
    if modal.should_close() && !dl.busy {
        send(out, FmMsg::CloseDialog(id));
    }
}

/// The Disk use tab (#259): what takes the room below a folder.
fn usage_view(
    ui: &mut egui::Ui,
    s: &FileSession,
    tables: &mut std::collections::BTreeMap<String, telepad_app::grid::TableState>,
    out: &mut Vec<Msg>,
) {
    use crate::table::{self, Col as TCol, Ev, Kind as TKind, Spec};
    let id = s.id;
    let Some(v) = &s.usage else {
        ui.label(RichText::new("Right-click a folder ▸ Disk use of this folder.").weak());
        return;
    };
    let place = where_text(s, v.side);
    ui.horizontal(|ui| {
        if v.running {
            ui.spinner();
            ui.label(format!("{} items counted", v.items));
            if ui.button(il(icons::STOP, "Cancel")).clicked() {
                send(out, FmMsg::UsageCancel(id));
            }
        } else {
            let label = if v.scan.is_some() { "Scan again" } else { "Scan" };
            if ui
                .button(il(icons::DISKS, label))
                .on_hover_text("Counts every file and folder below; links are not followed, other drives / file systems are not entered")
                .clicked()
            {
                send(out, FmMsg::UsageRun(id));
            }
        }
        // Where in the tree: each part goes back up to it.
        let root_name = v.scan.as_ref().map_or(v.root.as_str(), |sc| sc.root.name.as_str());
        if ui.link(RichText::new(root_name).monospace()).clicked() {
            send(out, FmMsg::UsageUp { id, depth: 0 });
        }
        for (i, n) in v.at.iter().enumerate() {
            ui.label("›");
            if ui.link(RichText::new(n).monospace()).clicked() {
                send(out, FmMsg::UsageUp { id, depth: i + 1 });
            }
        }
        ui.label(RichText::new(format!("on {place}")).weak());
    });
    if let Some(e) = &v.error {
        ui.colored_label(red(), format!("{} {e}", icons::X_CIRCLE));
    }
    let (Some(sc), Some(node)) = (&v.scan, v.shown()) else {
        if !v.running && v.error.is_none() {
            ui.label(
                RichText::new(format!(
                    "Nothing is counted until you click Scan. Folder: {}",
                    v.root
                ))
                .weak(),
            );
        }
        return;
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
    if sc.cancelled {
        notes.push("cancelled: not complete".into());
    }
    if sc.timed_out {
        notes.push("stopped after 5 minutes: not complete".into());
    }
    if sc.full {
        notes.push("stopped at 2 million items: not complete".into());
    }
    let warn = node.denied > 0 || sc.cancelled || sc.timed_out || sc.full;
    let text = RichText::new(notes.join(" · "));
    ui.label(if warn {
        text.color(amber())
    } else {
        text.weak()
    });
    let total = node.bytes.max(1);
    let cells: Vec<Vec<String>> = node
        .children
        .iter()
        .map(|c| {
            vec![
                c.name.clone(),
                human_size(c.bytes),
                format!("{:.1} %", c.bytes as f64 * 100.0 / total as f64),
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
    let cols = [
        TCol::new("Name").initial(240.0),
        TCol::new("Size"),
        TCol::new("Share").initial(200.0),
        TCol::new("Files"),
        TCol::new("Note").remainder(),
    ];
    let spec = Spec::new(("files-usage", id), "Disk use", &cols)
        .kind(TKind::Fill)
        .row_h(ROW);
    let st = table::state_in(tables, format!("files-usage:{id}"));
    let o = table::show(ui, &spec, st, &cells, |ui, ev| match ev {
        Ev::Cell { row, col } => {
            let c = &node.children[row];
            match col {
                0 => {
                    let icon = if c.is_dir { icons::FOLDER } else { icons::INFO };
                    let t = format!("{icon} {}", c.name);
                    cell(
                        ui,
                        if c.rest {
                            RichText::new(t).italics().weak()
                        } else {
                            RichText::new(t)
                        },
                    );
                }
                2 => {
                    let f = c.bytes as f32 / total as f32;
                    let (r, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width() - 4.0, 10.0),
                        egui::Sense::hover(),
                    );
                    ui.painter()
                        .rect_filled(r, 2.0, ui.visuals().faint_bg_color);
                    let mut fill = r;
                    fill.set_width(r.width() * f.clamp(0.0, 1.0));
                    ui.painter()
                        .rect_filled(fill, 2.0, ui.visuals().selection.bg_fill);
                    ui.painter().text(
                        r.right_center() - egui::vec2(2.0, 0.0),
                        egui::Align2::RIGHT_CENTER,
                        &cells[row][2],
                        egui::FontId::proportional(10.0),
                        ui.visuals().text_color(),
                    );
                }
                4 => {
                    ui.colored_label(amber(), &cells[row][4]);
                }
                col => table::weak(ui, &cells[row][col]),
            }
        }
        Ev::Menu { row, .. } => {
            let c = &node.children[row];
            if c.is_dir
                && ui
                    .button(il(icons::FOLDER_OPEN, "Open (what is inside)"))
                    .clicked()
            {
                send(
                    out,
                    FmMsg::UsageInto {
                        id,
                        name: c.name.clone(),
                    },
                );
                ui.close();
            }
            let label = if c.rest {
                "Show the folder in the pane"
            } else {
                "Show in the pane"
            };
            if ui.button(il(icons::ARROW_RIGHT, label)).clicked() {
                send(
                    out,
                    FmMsg::UsageGo {
                        id,
                        name: c.name.clone(),
                    },
                );
                ui.close();
            }
        }
        _ => {}
    });
    if let Some((row, _)) = o.double_clicked {
        let c = &node.children[row];
        if c.is_dir {
            send(
                out,
                FmMsg::UsageInto {
                    id,
                    name: c.name.clone(),
                },
            );
        } else {
            send(
                out,
                FmMsg::UsageGo {
                    id,
                    name: c.name.clone(),
                },
            );
        }
    }
    out.extend(o.msgs);
}

/// The checksum part of Properties (#259): made on a click, Copy, and a
/// box for the value expected.
fn checksums(
    ui: &mut egui::Ui,
    id: u64,
    sums: Option<&Result<telepad_core::files::checksum::Sums, String>>,
    summing: bool,
    d: &mut FileDraft,
    out: &mut Vec<Msg>,
) {
    ui.separator();
    match sums {
        None if summing => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Reading the file for its checksums…");
            });
        }
        None => {
            if ui
                .button(il(icons::SHIELD, "Checksums (SHA-256, MD5)"))
                .on_hover_text(
                    "Reads the whole file; on a host with sha256sum / md5sum, or over SFTP",
                )
                .clicked()
            {
                send(out, FmMsg::Checksum(id));
            }
        }
        Some(Err(e)) => {
            ui.colored_label(red(), format!("{} {e}", icons::X_CIRCLE));
            if ui.button("Try again").clicked() {
                send(out, FmMsg::Checksum(id));
            }
        }
        Some(Ok(s)) => {
            egui::Grid::new(("files-sums", id))
                .num_columns(3)
                .spacing([12.0, 4.0])
                .show(ui, |ui| {
                    for (label, v) in [("SHA-256", &s.sha256), ("MD5", &s.md5)] {
                        ui.label(label);
                        ui.add(egui::Label::new(RichText::new(v).monospace().small()).wrap());
                        if ui.small_button(il(icons::CLONE, "Copy")).clicked() {
                            out.push(Msg::CopyText {
                                text: v.clone(),
                                notice: format!("{label} copied to clipboard"),
                            });
                        }
                        ui.end_row();
                    }
                });
            ui.label(RichText::new(format!("Made by {}", s.how)).weak().small());
            ui.horizontal(|ui| {
                ui.label("Expected");
                ui.add(
                    egui::TextEdit::singleline(&mut d.expected_sum)
                        .hint_text("paste a SHA-256 or MD5")
                        .desired_width(300.0)
                        .font(egui::TextStyle::Monospace),
                );
                match s.check(&d.expected_sum) {
                    Some(true) => {
                        ui.colored_label(green(), format!("{} Match", icons::CHECK_CIRCLE));
                    }
                    Some(false) => {
                        ui.colored_label(red(), format!("{} No match", icons::X_CIRCLE));
                    }
                    None => {}
                }
            });
        }
    }
}

/// OK / Cancel; `danger` paints OK red. `Some` when OK was clicked.
fn buttons(ui: &mut egui::Ui, busy: bool, ok: &str, danger: bool) -> Option<()> {
    let mut clicked = None;
    ui.horizontal(|ui| {
        let r = if danger {
            act_button(ui, !busy, Act::Danger, &il(icons::TRASH, ok))
        } else {
            ui.add_enabled(!busy, egui::Button::new(ok))
        };
        if r.clicked() {
            clicked = Some(());
        }
        if busy {
            ui.spinner();
        }
        if ui.add_enabled(!busy, egui::Button::new("Cancel")).clicked() {
            ui.close();
        }
    });
    clicked
}

/// When a history line was written: UTC time, or "this session" for lines
/// not read back from history.db yet (they get their time when the window
/// opens again).
pub fn when(at: Option<i64>) -> String {
    at.map(|t| format!("{} UTC", telepad_core::history::format_utc(t)))
        .unwrap_or_else(|| "this session".into())
}

pub fn outcome_text(o: Outcome) -> (&'static str, Color32) {
    match o {
        Outcome::Done => ("done", green()),
        Outcome::Failed => ("failed", red()),
        Outcome::Cancelled => ("cancelled", crate::widgets::pal().amber),
        Outcome::RolledBack => ("rolled back", red()),
    }
}

/// The local folder of a transfer line (download target / upload source).
fn local_folder(e: &HistEntry) -> Option<String> {
    if e.kind != HistKind::Transfer {
        return None;
    }
    let lines: Vec<&str> = e.detail.lines().collect();
    if e.title.starts_with("Download") {
        lines
            .iter()
            .find_map(|l| l.strip_prefix("→ "))
            .map(str::to_string)
    } else {
        lines.first().map(|s| s.to_string())
    }
}

/// History tab of the transfer panel (#100).
fn history_view(
    ui: &mut egui::Ui,
    s: &FileSession,
    d: &mut FileDraft,
    tables: &mut std::collections::BTreeMap<String, telepad_app::grid::TableState>,
    out: &mut Vec<Msg>,
) {
    let id = s.id;
    ui.horizontal_wrapped(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut d.history_filter)
                .hint_text(format!("{} Filter", icons::SEARCH))
                .desired_width(180.0),
        );
        egui::ComboBox::from_id_salt(("files-history-dir", id))
            .selected_text(match d.history_dir {
                None => "All",
                Some(Direction::Upload) => "Uploads",
                Some(Direction::Download) => "Downloads",
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut d.history_dir, None, "All");
                ui.selectable_value(&mut d.history_dir, Some(Direction::Upload), "Uploads");
                ui.selectable_value(&mut d.history_dir, Some(Direction::Download), "Downloads");
            });
        ui.checkbox(&mut d.history_failed, "Not done only")
            .on_hover_text("Failed and cancelled lines only");
        ui.separator();
        if ui
            .button(il(icons::EXPORT, "Export…"))
            .on_hover_text("The lines shown, as CSV")
            .clicked()
        {
            send(out, FmMsg::HistoryExport(id));
        }
        if d.history_clear {
            ui.label("Clear this host's history?");
            if act_button(ui, true, Act::Danger, &il(icons::TRASH, "Clear")).clicked() {
                send(out, FmMsg::HistoryClear(id));
            }
            if ui.button("Cancel").clicked() {
                d.history_clear = false;
            }
        } else if act_button(
            ui,
            !s.history.is_empty(),
            Act::Danger,
            &il(icons::TRASH, "Clear…"),
        )
        .clicked()
        {
            d.history_clear = true;
        }
    });
    let shown = history_shown(s, d);
    if shown.is_empty() {
        ui.label(RichText::new("Nothing here yet: transfers, new / rename / delete / permissions and editor saves are listed as they happen.").weak());
        return;
    }
    use crate::table::{self, Col as TCol, Ev, Kind as TKind, Spec};
    // Newest first, as before.
    let list: Vec<_> = shown.iter().rev().collect();
    let cols = [
        TCol::new("Time (UTC)"),
        TCol::new("Action").initial(260.0),
        TCol::new("Outcome"),
        TCol::new("Size"),
        TCol::new("Duration"),
        TCol::new("Method"),
        TCol::new("Error").remainder(),
        TCol::action(""),
    ];
    let cells: Vec<Vec<String>> = list
        .iter()
        .map(|e| {
            vec![
                when(e.at),
                e.title.clone(),
                outcome_text(e.outcome).0.to_string(),
                e.bytes
                    .filter(|b| *b > 0)
                    .map(human_size)
                    .unwrap_or_default(),
                e.duration_ms
                    .map(|ms| format!("{:.1} s", ms as f64 / 1000.0))
                    .unwrap_or_default(),
                e.method.clone(),
                first_line(&e.error).to_string(),
                String::new(),
            ]
        })
        .collect();
    let title = format!("File history {}", s.host.alias);
    let spec = Spec::new(("files-history", id), &title, &cols)
        .kind(TKind::Fill)
        .row_h(ROW);
    let o = table::show(
        ui,
        &spec,
        table::state_in(tables, format!("files-history:{id}")),
        &cells,
        |ui, ev| {
            if let Ev::Cell { row, col } = ev {
                let e = list[row];
                match col {
                    0 => {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&cells[row][0]).weak().small().monospace(),
                            )
                            .selectable(false),
                        );
                    }
                    1 => {
                        let icon = match e.kind {
                            HistKind::Transfer if e.title.starts_with("Upload") => {
                                icons::ARROW_RIGHT
                            }
                            HistKind::Transfer => icons::ARROW_LEFT,
                            _ => icons::FOLDER,
                        };
                        ui.add(
                            egui::Label::new(format!("{icon} {}", e.title))
                                .truncate()
                                .selectable(false),
                        )
                        .on_hover_text(&e.detail);
                    }
                    2 => {
                        let (text, color) = outcome_text(e.outcome);
                        ui.colored_label(color, text);
                    }
                    6 => {
                        if !e.error.is_empty() {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&cells[row][6]).color(red()).small(),
                                )
                                .truncate()
                                .selectable(false),
                            )
                            .on_hover_text(&e.error);
                        }
                    }
                    7 => {
                        if let Some(dir) = local_folder(e)
                            && ui
                                .small_button(icons::FOLDER)
                                .on_hover_text(format!("Show {dir} in the file manager"))
                                .clicked()
                        {
                            send(out, FmMsg::HistoryOpenFolder { id, path: dir });
                        }
                    }
                    c => table::weak(ui, &cells[row][c]),
                }
            }
        },
    );
    out.extend(o.msgs);
}

fn first_line(s: &str) -> &str {
    s.lines().next().unwrap_or(s)
}

/// Marker and colour of a compared entry (#131), seen from `side`.
fn mark_style(m: Diff, side: Side) -> (&'static str, Color32) {
    use icons::{CARET_DOWN, CARET_UP, EQUALS, NOT_EQUALS, PLUS};
    let newer_here = matches!(
        (m, side),
        (Diff::NewerLeft, Side::Local) | (Diff::NewerRight, Side::Remote)
    );
    let only_here = matches!(
        (m, side),
        (Diff::OnlyLeft, Side::Local) | (Diff::OnlyRight, Side::Remote)
    );
    match m {
        Diff::Same => (EQUALS, crate::widgets::pal().grey),
        _ if only_here => (PLUS, green()),
        _ if newer_here => (CARET_UP, Color32::from_rgb(70, 140, 230)),
        Diff::Different => (NOT_EQUALS, usage_color(80.0)),
        _ => (CARET_DOWN, crate::widgets::pal().grey),
    }
}

fn transfer_summary(o: &TransferOptions) -> String {
    let mut v = vec![format!("Mode: {}", o.mode.title())];
    if o.newer_only {
        v.push("new and updated files only".into());
    }
    if !o.exclude.is_empty() {
        v.push(format!("excluded: {}", o.exclude.join(", ")));
    }
    v.join(" · ")
}

/// Synchronize (#131): direction and depth, a preview of every change, then Run.
fn sync_dialog(ui: &mut egui::Ui, s: &FileSession, d: &mut FileDraft, out: &mut Vec<Msg>) {
    let id = s.id;
    let Some(v) = &s.sync else {
        return;
    };
    let right_name = if s.host.is_local() {
        "this computer".to_string()
    } else {
        s.host.alias.clone()
    };
    let modal = egui::Modal::new(egui::Id::unique(("files-sync", id))).show(ui.ctx(), |ui| {
        ui.set_width(620.0);
        ui.heading(il(icons::SYNC, "Synchronize"));
        egui::Grid::new(("sync-dirs", id)).spacing([10.0, 4.0]).show(ui, |ui| {
            ui.label("Left (this computer)");
            ui.label(RichText::new(&v.left).monospace());
            ui.end_row();
            ui.label(format!("Right ({right_name})"));
            ui.label(RichText::new(&v.right).monospace());
            ui.end_row();
        });
        ui.add_space(4.0);
        let before = d.sync;
        ui.horizontal_wrapped(|ui| {
            for dir in SyncDir::ALL {
                ui.radio_value(&mut d.sync.dir, dir, dir.title());
            }
        });
        ui.checkbox(&mut d.sync.recursive, "Also the folders inside (recursive)");
        ui.add_enabled_ui(d.sync.dir != SyncDir::Both, |ui| {
            ui.checkbox(
                &mut d.sync.delete,
                act_text(Act::Danger, "Delete files the source does not have"),
            )
            .on_hover_text("Off by default; never for both ways. Every delete is listed below first.");
        });
        ui.label(RichText::new(format!("Transfer settings: {}", transfer_summary(&s.opts))).weak().small());
        if d.sync != before && v.plan.is_some() {
            // The preview no longer matches the form: plan again.
            send(out, FmMsg::SyncPreview(id));
        }
        ui.separator();
        match (&v.plan, v.busy) {
            (_, true) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Comparing the folders…");
                });
            }
            (None, false) => {
                ui.label(RichText::new("Preview first: nothing changes until you click Synchronize.").weak());
            }
            (Some(Err(e)), false) => {
                ui.colored_label(red(), format!("{} {e}", icons::X_CIRCLE));
            }
            (Some(Ok(p)), false) if p.is_empty() => {
                ui.label(format!("{} The folders are already in sync.", icons::CHECK));
            }
            (Some(Ok(p)), false) => {
                let files = |v: &[telepad_core::files::transfer::Item]| v.iter().filter(|i| !i.is_dir).count();
                ui.label(format!(
                    "{} file(s) left → right, {} right → left, {} delete(s)",
                    files(&p.upload),
                    files(&p.download),
                    p.delete_left.len() + p.delete_right.len()
                ));
                egui::ScrollArea::vertical()
                    .id_salt(("sync-list", id))
                    .max_height(260.0)
                    .show(ui, |ui| {
                        for it in &p.upload {
                            let what = if it.exists.is_some() { "replace" } else { "copy" };
                            ui.label(RichText::new(format!("→ {what}  {}", it.label)).monospace().small());
                        }
                        for it in &p.download {
                            let what = if it.exists.is_some() { "replace" } else { "copy" };
                            ui.label(RichText::new(format!("← {what}  {}", it.label)).monospace().small());
                        }
                        for g in &p.delete_left {
                            ui.label(act_text(Act::Danger, &format!("{} delete on the left  {}", icons::X, g.label)).monospace().small());
                        }
                        for g in &p.delete_right {
                            ui.label(act_text(Act::Danger, &format!("{} delete on the right  {}", icons::X, g.label)).monospace().small());
                        }
                    });
            }
        }
        ui.separator();
        ui.horizontal(|ui| {
            if ui.add_enabled(!v.busy, egui::Button::new(il(icons::SEARCH, "Preview"))).clicked() {
                send(out, FmMsg::SyncPreview(id));
            }
            let can_run = !v.busy && matches!(&v.plan, Some(Ok(p)) if !p.is_empty());
            let deletes = matches!(&v.plan, Some(Ok(p)) if !p.delete_left.is_empty() || !p.delete_right.is_empty());
            let kind = if deletes { Act::Danger } else { Act::Add };
            if act_button(ui, can_run, kind, &il(icons::SYNC, "Synchronize")).clicked() {
                send(out, FmMsg::SyncRun(id));
            }
            if ui.button("Cancel").clicked() {
                send(out, FmMsg::SyncClose(id));
            }
        });
    });
    if modal.should_close() {
        send(out, FmMsg::SyncClose(id));
    }
}

/// Transfer settings (#131): mode, new and updated files only, excluded folders.
fn options_dialog(ui: &mut egui::Ui, s: &FileSession, d: &mut FileDraft, out: &mut Vec<Msg>) {
    let id = s.id;
    if !d.show_opts {
        return;
    }
    let modal = egui::Modal::new(egui::Id::unique(("files-opts", id))).show(ui.ctx(), |ui| {
        ui.set_width(520.0);
        ui.heading(il(icons::FUNNEL, "Transfer settings"));
        ui.label(RichText::new(format!("Kept for {} — used by Upload / Download, drag and drop, F5 and Synchronize", s.host.alias)).weak());
        ui.add_space(6.0);
        ui.strong("Mode");
        for m in TransferMode::ALL {
            let hint = match m {
                TransferMode::Default => "text for known text files (.txt, .conf, .sh, .php, .json …), binary for the rest",
                TransferMode::Text => "every file as text: line endings become the target's (CRLF on Windows, LF on hosts)",
                TransferMode::Binary => "bytes unchanged",
            };
            ui.radio_value(&mut d.opts_form.mode, m, m.title()).on_hover_text(hint);
        }
        ui.label(RichText::new("Text needs SFTP or this computer; scp and rsync always copy bytes as they are.").weak().small());
        ui.add_space(6.0);
        ui.checkbox(&mut d.opts_form.newer_only, "New and updated files only")
            .on_hover_text("An existing file is replaced only when the copied one is newer; no question");
        let sftp = s.mode != Mode::Fallback;
        ui.add_enabled_ui(sftp, |ui| {
            ui.checkbox(&mut d.opts_form.verify, "Verify after the copy")
                .on_hover_text("Compares the SHA-256 of both sides; the host's with sha256sum, or read back over SFTP. A difference is an error, and Retry copies that file again.")
                .on_disabled_hover_text("Needs SFTP on the host");
            ui.horizontal(|ui| {
                ui.label("Small files at once");
                let max = telepad_core::files::transfer::MAX_PARALLEL;
                ui.add(egui::DragValue::new(&mut d.opts_form.parallel).range(1..=max))
                    .on_hover_text("Files under 1 MiB go over this many SFTP connections, each its own SSH login")
                    .on_disabled_hover_text("Needs SFTP on the host");
            });
        });
        ui.add_space(6.0);
        ui.strong("Exclude folders");
        ui.add(
            egui::TextEdit::singleline(&mut d.opts_exclude)
                .hint_text("node_modules; .git; dist  (* and ? allowed)")
                .desired_width(f32::INFINITY),
        );
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if act_button(ui, true, Act::Edit, &il(icons::SAVE, "Save")).clicked() {
                send(out, FmMsg::OptionsSave(id));
            }
            if ui.button("Cancel").clicked() {
                send(out, FmMsg::OptionsClose(id));
            }
        });
    });
    if modal.should_close() {
        send(out, FmMsg::OptionsClose(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Key, Modifiers};
    use telepad_app::files::FolderSize;

    /// A file window drawn without a screen, fed with real key events.
    struct Win {
        ctx: egui::Context,
        s: FileSession,
        d: FileDraft,
        tables: std::collections::BTreeMap<String, telepad_app::grid::TableState>,
        places: std::collections::BTreeMap<String, Places>,
    }

    impl Win {
        fn new() -> Self {
            let entry = |name: &str, kind| Entry {
                name: name.into(),
                kind,
                size: 5,
                ..Default::default()
            };
            let mut s = FileSession::default();
            s.id = 7;
            s.status = Status::Ready;
            for (p, path) in [(&mut s.local, "/home/me"), (&mut s.remote, "/srv")] {
                p.path = path.into();
                p.entries = vec![entry("docs", Kind::Dir), entry("a.txt", Kind::File)];
                p.entries
                    .extend((0..200).map(|i| entry(&format!("f{i:03}"), Kind::File)));
            }
            let d = FileDraft {
                active: Some(Side::Local),
                ..Default::default()
            };
            let mut w = Win {
                ctx: egui::Context::default(),
                s,
                d,
                tables: Default::default(),
                places: Default::default(),
            };
            w.frame(vec![]);
            w.frame(vec![]);
            w
        }

        fn frame(&mut self, events: Vec<Event>) -> Vec<FmMsg> {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 800.0),
                )),
                events,
                ..Default::default()
            };
            let mut out = Vec::new();
            let Win {
                ctx,
                s,
                d,
                tables,
                places,
            } = self;
            let shared = Shared {
                places,
                clip: None,
                shelf: &[],
            };
            let mut o = ctx.run_ui(input, |ui| {
                outside_events(ui.ctx());
                window(ui, s, d, &shared, tables, true, &mut out, Instant::now());
                quick_look(ui, s, d, &mut out);
                drop_menu(ui, s, d, &mut out);
                dialog(ui, s, d, &mut out);
                ask(ui, s, tables, &mut out);
                options_dialog(ui, s, d, &mut out);
            });
            // No renderer in a test: drop the font-atlas upload on purpose.
            o.textures_delta.clear();
            out.into_iter()
                .filter_map(|m| match m {
                    Msg::Files(m) => Some(m),
                    _ => None,
                })
                .collect()
        }

        fn press(&mut self, key: Key, modifiers: Modifiers) -> Vec<FmMsg> {
            let e = Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            };
            let mut up = e.clone();
            if let Event::Key { pressed, .. } = &mut up {
                *pressed = false;
            }
            let out = self.frame(vec![Event::ModifiersChanged(modifiers), e]);
            self.frame(vec![up, Event::ModifiersChanged(Modifiers::NONE)]);
            out
        }

        fn picked(&self, side: Side) -> Vec<&str> {
            self.d.selected(side).iter().map(String::as_str).collect()
        }
    }

    #[test]
    fn the_file_list_works_from_the_keyboard() {
        let (none, ctrl) = (Modifiers::NONE, Modifiers::COMMAND);
        let mut w = Win::new();
        // `..`, then the folder, which Enter opens.
        w.press(Key::ArrowDown, none);
        w.press(Key::ArrowDown, none);
        assert_eq!(w.picked(Side::Local), ["docs"]);
        let m = w.press(Key::Enter, none);
        assert!(matches!(&m[..], [FmMsg::Enter { name, .. }] if name == "docs"));
        w.press(Key::ArrowDown, Modifiers::SHIFT);
        assert_eq!(w.picked(Side::Local), ["a.txt", "docs"]);
        // Tab: the other pane, and back; egui's own focus does not move.
        w.press(Key::Tab, none);
        assert_eq!(w.d.active, Some(Side::Remote));
        w.press(Key::End, none);
        assert_eq!(w.picked(Side::Remote), ["f199"]);
        assert_eq!(
            w.picked(Side::Local).len(),
            2,
            "the other pane keeps its own"
        );
        w.press(Key::Tab, none);
        assert_eq!(w.d.active, Some(Side::Local));
        // Letters; any other key between them begins a new name.
        w.frame(vec![Event::Text("f199".into())]);
        w.frame(vec![Event::Cut]);
        w.frame(vec![Event::Text("doc".into())]);
        assert_eq!(w.picked(Side::Local), ["docs"]);
        w.press(Key::F6, none);
        w.frame(vec![Event::Text("f".into())]);
        w.frame(vec![Event::Text("1".into())]);
        w.frame(vec![Event::Text("5".into())]);
        assert_eq!(w.picked(Side::Local), ["f150"]);
        for (key, m) in [(Key::Backspace, none), (Key::ArrowUp, Modifiers::ALT)] {
            assert!(matches!(&w.press(key, m)[..], [FmMsg::Up { .. }]));
        }
        for (key, m) in [(Key::F6, none), (Key::R, ctrl)] {
            assert!(matches!(&w.press(key, m)[..], [FmMsg::Refresh { .. }]));
        }
        let m = w.press(Key::F5, none);
        assert!(matches!(&m[..], [FmMsg::Copy { names, .. }] if names == &["f150"]));
        let m = w.press(Key::C, ctrl | Modifiers::SHIFT);
        assert!(matches!(&m[..], [FmMsg::CopyPath { .. }]));
        for (key, m, want) in [
            (Key::N, ctrl | Modifiers::SHIFT, OpKind::NewFolder),
            (Key::F7, none, OpKind::NewFolder),
            (Key::Enter, Modifiers::ALT, OpKind::Properties),
            (Key::F2, none, OpKind::Rename),
            (Key::F4, none, OpKind::Edit),
            (Key::Delete, none, OpKind::Delete),
        ] {
            let m = w.press(key, m);
            assert!(
                matches!(&m[..], [FmMsg::Ask { op, .. }] if *op == want),
                "{key:?}"
            );
        }
        w.press(Key::A, ctrl);
        assert_eq!(w.picked(Side::Local).len(), 202);
    }

    #[test]
    fn search_opens_from_the_keyboard_and_follows_the_typing_here() {
        use telepad_core::files::search::{Hit, Stats};
        let mut w = Win::new();
        let m = w.press(Key::F, Modifiers::COMMAND | Modifiers::SHIFT);
        assert!(matches!(
            &m[..],
            [FmMsg::SearchShow {
                side: Side::Local,
                ..
            }]
        ));
        // What update() does with it.
        w.d.show_search = true;
        w.d.search_focus = true;
        w.s.search = Some(telepad_app::files::SearchView {
            side: Side::Local,
            root: "/home/me".into(),
            ..Default::default()
        });
        w.frame(vec![]);
        assert!(
            w.ctx.memory(|m| m.has_focus(search_box(7))),
            "the box takes the keys"
        );
        // This computer: no Enter needed, a pause in the typing is enough.
        let mut msgs = w.frame(vec![Event::Text("rep".into())]);
        assert_eq!(w.d.search_text, "rep");
        std::thread::sleep(FileDraft::SEARCH_DELAY + std::time::Duration::from_millis(50));
        msgs.extend(w.frame(vec![]));
        msgs.extend(w.frame(vec![]));
        let runs = msgs
            .iter()
            .filter(|m| matches!(m, FmMsg::SearchRun(7)))
            .count();
        assert_eq!(runs, 1, "{msgs:?}");
        // Results, with a content line, drawn without a fault.
        let v = w.s.search.as_mut().unwrap();
        v.text = "rep".into();
        v.hits = vec![
            Hit {
                path: "/home/me/a/report.txt".into(),
                name: "report.txt".into(),
                is_dir: false,
                size: 10,
                mtime: Some(1),
                line: Some((3, "the report".into())),
            },
            Hit {
                path: "/home/me/reports".into(),
                name: "reports".into(),
                is_dir: true,
                size: 0,
                mtime: None,
                line: None,
            },
        ];
        v.stats = Some(Stats {
            hits: 2,
            full: true,
            denied: 2,
            binary: 1,
            ..Default::default()
        });
        assert!(
            w.frame(vec![]).is_empty(),
            "the same text is not searched again"
        );
        // A host: only Search / Enter.
        let v = w.s.search.as_mut().unwrap();
        v.side = Side::Remote;
        v.hits.clear();
        v.stats = None;
        w.d.search_focus = true;
        w.frame(vec![]);
        w.frame(vec![Event::Text("x".into())]);
        std::thread::sleep(FileDraft::SEARCH_DELAY + std::time::Duration::from_millis(50));
        assert!(w.frame(vec![]).is_empty(), "nothing while typing on a host");
        let m = w.press(Key::Enter, Modifiers::NONE);
        assert!(matches!(&m[..], [FmMsg::SearchRun(7)]), "{m:?}");
    }

    #[test]
    fn sizes_disk_use_and_checksums_are_drawn() {
        use telepad_core::files::checksum::Sums;
        use telepad_core::files::usage::{Node, Scan};
        let mut w = Win::new();
        w.s.local.sizes.insert(
            "docs".into(),
            FolderSize::Done {
                bytes: 2048,
                partial: true,
            },
        );
        w.frame(vec![]);
        w.d.show_usage = true;
        let mut v = telepad_app::files::UsageView {
            side: Side::Local,
            root: "/home/me".into(),
            ..Default::default()
        };
        w.s.usage = Some(v.clone());
        w.frame(vec![]);
        v.scan = Some(Scan {
            root: Node {
                name: "me".into(),
                is_dir: true,
                bytes: 300,
                denied: 1,
                children: vec![
                    Node {
                        name: "docs".into(),
                        is_dir: true,
                        bytes: 200,
                        files: 3,
                        denied: 1,
                        ..Default::default()
                    },
                    Node {
                        name: "4 more files".into(),
                        bytes: 100,
                        files: 4,
                        rest: true,
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
            cancelled: true,
            ..Default::default()
        });
        w.s.usage = Some(v);
        assert!(w.frame(vec![]).is_empty());
        w.frame(vec![]);
        w.d.show_usage = false;
        w.s.dialog = Some(telepad_app::files::Dialog {
            side: Side::Local,
            dir: "/home/me".into(),
            kind: DialogKind::Properties {
                item: Entry {
                    name: "a.txt".into(),
                    kind: Kind::File,
                    size: 3,
                    ..Default::default()
                },
                path: "/home/me/a.txt".into(),
                measure: None,
                sums: Some(Ok(Sums {
                    sha256: "a".repeat(64),
                    md5: "b".repeat(32),
                    how: "this computer".into(),
                })),
                summing: false,
            },
            busy: false,
            error: None,
        });
        w.d.expected_sum = "B".repeat(32);
        w.frame(vec![]);
        w.frame(vec![]);
    }

    #[test]
    fn archives_are_drawn_bar_loading_screen_and_dialogs() {
        use telepad_core::files::archive::{Format, Index};
        let mut w = Win::new();
        w.s.remote.busy = Some(telepad_app::files::Busy {
            what: "Reading big.zip (1.0 GiB) over SFTP to this computer".into(),
            done: 1 << 29,
            total: Some(1 << 30),
        });
        w.frame(vec![]);
        // The loading screen's Cancel, found by its text.
        let ix = std::sync::Arc::new(Index {
            format: Format::Zip,
            items: vec![],
            file_size: 1,
        });
        w.s.remote.busy = None;
        w.s.remote.archive = Some(telepad_app::files::InArchive {
            name: "big.zip".into(),
            path: "/srv/big.zip".into(),
            local: "C:/t/0.archive".into(),
            index: ix,
            inside: "etc/conf.d".into(),
            folder: "/srv".into(),
        });
        w.frame(vec![]);
        w.frame(vec![]);
        for kind in [
            DialogKind::Compress {
                items: vec!["a".into(), "b".into()],
            },
            DialogKind::ArchivePassword {
                name: "big.zip".into(),
            },
            DialogKind::ArchiveExisting {
                existing: vec!["x".into(); 250],
                files: 300,
                bytes: 4096,
            },
        ] {
            w.s.dialog = Some(telepad_app::files::Dialog {
                side: Side::Local,
                dir: "/home/me".into(),
                kind,
                busy: false,
                error: Some("example".into()),
            });
            w.frame(vec![]);
            w.frame(vec![]);
        }
        // A double-click on an archive opens it, not the editor.
        let e = Entry {
            name: "x.tar.gz".into(),
            kind: Kind::File,
            ..Default::default()
        };
        let mut out = vec![];
        w.s.remote.archive = None;
        open_entry(&w.s, Side::Remote, &e, &mut out);
        assert!(
            matches!(&out[..], [Msg::Files(FmMsg::ArchiveOpen { name, .. })] if name == "x.tar.gz")
        );
    }

    #[test]
    fn the_transfer_queue_and_its_question_are_drawn() {
        use telepad_core::files::transfer::Item;
        let mut w = Win::new();
        let mk = |id: u64, state: TState| telepad_app::files::Transfer {
            id,
            direction: Direction::Upload,
            title: format!("Upload t{id}"),
            sources: vec![("/home/me/a".into(), false)],
            dest: "/srv".into(),
            rsync: false,
            state,
            items: (0..3)
                .map(|i| Item {
                    label: format!("f{i}"),
                    size: 10,
                    exists: Some((5, Some(1))),
                    ..Default::default()
                })
                .collect(),
            decisions: Default::default(),
            current: "f0".into(),
            done_items: 0,
            bytes_total: 30,
            bytes_done: 10,
            started: Instant::now().checked_sub(std::time::Duration::from_secs(5)),
            errors: vec![],
            opts: Default::default(),
            between: None,
            paused: id == 2,
            paused_at: None,
            previous: None,
            done: Default::default(),
            bad: Default::default(),
            verified: Some(3),
        };
        let failed = TState::Failed("lost".into());
        w.s.transfers = vec![
            mk(1, TState::Running),
            mk(2, TState::Running),
            mk(3, TState::Queued),
            mk(4, failed),
            mk(5, TState::Asking),
        ];
        assert!(w.frame(vec![]).is_empty());
        w.s.ask = Some(telepad_app::files::Ask {
            transfer: 5,
            conflicts: vec![0, 1, 2],
        });
        w.d.show_opts = true;
        w.frame(vec![]);
        assert!(w.frame(vec![]).is_empty(), "drawing alone answers nothing");
        let d = std::time::Duration::from_secs;
        assert_eq!(
            (clock(d(65)), clock(d(7390))),
            ("1:05".into(), "2:03:10".into())
        );
    }

    fn icons_window() -> Win {
        let mut w = Win::new();
        w.s.local.look.mode = ViewMode::Icons;
        w.frame(vec![]);
        w.frame(vec![]);
        w
    }

    #[test]
    fn the_icons_view_is_used_with_keys_wheel_and_mouse() {
        let none = Modifiers::NONE;
        let mut w = icons_window();
        let line = w.d.line[&Side::Local];
        assert!((3..8).contains(&line), "{line} icons in a line");
        w.press(Key::Home, none);
        w.press(Key::ArrowRight, none);
        assert_eq!(w.picked(Side::Local), ["docs"]);
        w.press(Key::ArrowDown, none);
        w.press(Key::ArrowLeft, none);
        // `..`, docs, a.txt, f000, f001 …
        let at = w.d.order[&Side::Local]
            .iter()
            .position(|n| *n == w.picked(Side::Local)[0]);
        assert_eq!(at, Some(line));
        w.press(Key::End, none);
        assert_eq!(w.picked(Side::Local), ["f199"]);
        w.frame(vec![]);
        assert_eq!(w.d.scroll_to, None);
        // In the details view the same keys do nothing to the files.
        w.press(Key::Tab, none);
        w.press(Key::Home, none);
        w.press(Key::ArrowRight, none);
        assert!(w.picked(Side::Remote).is_empty());
        // Ctrl + wheel over the left pane: one step larger.
        let over = Event::PointerMoved(egui::pos2(300.0, 400.0));
        w.frame(vec![over]);
        // egui spreads it over a few frames.
        let mut m = w.frame(vec![Event::Zoom(1.2)]);
        (0..30).for_each(|_| m.extend(w.frame(vec![])));
        let look = m.iter().find_map(|m| match m {
            FmMsg::Look { look, .. } => Some(look.icon),
            _ => None,
        });
        assert_eq!(look, Some(112), "{m:?}");
        // A double-click opens.
        let click = |pressed| Event::PointerButton {
            pos: egui::pos2(300.0, 400.0),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        w.press(Key::Tab, none);
        let mut got = vec![];
        for _ in 0..2 {
            got.extend(w.frame(vec![click(true)]));
            got.extend(w.frame(vec![click(false)]));
        }
        assert_eq!(w.picked(Side::Local).len(), 1);
        assert!(matches!(&got[..], [FmMsg::Editor { .. }]), "{got:?}");
    }

    #[test]
    fn groups_fold_and_the_keys_pass_over_their_titles() {
        use telepad_core::files::view::GroupBy;
        for mode in [ViewMode::Details, ViewMode::Icons] {
            let mut w = Win::new();
            w.s.local.look.mode = mode;
            w.s.local.look.group = GroupBy::Type;
            w.frame(vec![]);
            let first = |w: &Win| w.d.order[&Side::Local][..3].to_vec();
            assert_eq!(first(&w), ["..", "docs", "a.txt"], "folders, documents");
            assert_eq!(w.d.order[&Side::Local].len(), 203, "no titles among them");
            w.press(Key::End, Modifiers::NONE);
            assert_eq!(w.picked(Side::Local), ["f199"]);
            w.d.folded.insert((Side::Local, "Documents".into()));
            w.frame(vec![]);
            assert_eq!(first(&w), ["..", "docs", "f000"]);
            w.d.folded.insert((Side::Remote, "Folders".into()));
            w.frame(vec![]);
            assert_eq!(first(&w), ["..", "docs", "f000"], "the other pane's own");
        }
    }

    #[test]
    fn hidden_columns_and_file_kinds() {
        let mut w = Win::new();
        w.s.local.look.hidden = SortCol::HIDEABLE.into();
        w.frame(vec![]);
        w.frame(vec![]);
        let st = w
            .tables
            .iter()
            .find(|(k, _)| k.contains("Local"))
            .unwrap()
            .1;
        assert_eq!(st.filters.len(), 1, "only the name is left");
        let e = |name: &str| Entry {
            name: name.into(),
            kind: Kind::File,
            ..Default::default()
        };
        let kinds = [
            "a.rs", "a.zip", "a.png", "a.pdf", "a.sqlite", "a.pem", "a.sh", "a.xyz",
        ];
        let icons: std::collections::HashSet<_> =
            kinds.iter().map(|n| file_view::icon(&e(n))).collect();
        assert_eq!(icons.len(), kinds.len(), "each kind has its own");
    }

    #[test]
    fn thumbnails_are_asked_for_what_is_on_screen_once() {
        use telepad_app::files::ThumbItem;
        let mut w = icons_window();
        for i in 0..200 {
            w.s.local.entries[i + 2].name = format!("p{i:03}.png");
        }
        w.s.local.rev += 1;
        let ask = |m: Vec<FmMsg>| {
            m.into_iter().find_map(|m| match m {
                FmMsg::ThumbsWant { names, .. } => Some(names),
                _ => None,
            })
        };
        let names = ask(w.frame(vec![])).unwrap();
        assert!(
            names.contains("p000.png") && names.len() < 80,
            "{}",
            names.len()
        );
        let item = |n: &String| ThumbItem {
            side: Side::Local,
            path: telepad_app::files::join(true, "/home/me", n),
            name: n.clone(),
            stamp: (5, None),
        };
        w.s.thumbs
            .asked
            .insert(Side::Local, names.iter().map(item).collect());
        assert_eq!(ask(w.frame(vec![])), None, "asked already");
        w.press(Key::End, Modifiers::NONE);
        // It scrolls there over a few frames.
        let last = (0..60).filter_map(|_| ask(w.frame(vec![]))).last();
        let more = last.unwrap();
        assert!(more.contains("p199.png") && !more.contains("p000.png"));
        // Off: nothing is asked.
        let p = w.places.entry(place_key(&w.s, Side::Local).to_string());
        p.or_default().views.thumbs = Some(false);
        w.s.thumbs.asked.clear();
        assert_eq!(ask(w.frame(vec![])), None);
    }

    /// `cargo test --release -p telepad-gui hundred_thousand -- --ignored --nocapture`
    #[test]
    #[ignore = "measures the time of a frame"]
    fn a_hundred_thousand_files_scroll() {
        for mode in [ViewMode::Details, ViewMode::Icons] {
            let mut w = Win::new();
            w.s.local.look.mode = mode;
            w.s.local.entries = (0..100_000)
                .map(|i| Entry {
                    name: format!("File {:05}.log", (i * 7919) % 100_000),
                    kind: Kind::File,
                    size: i * 37,
                    mtime: Some(1_700_000_000 + i as i64),
                    perm: Some(0o644),
                    ..Default::default()
                })
                .collect();
            w.s.local.rev += 1;
            let t = Instant::now();
            w.frame(vec![]);
            let first = t.elapsed();
            let at = egui::pos2(300.0, 400.0);
            let mut times = vec![];
            for _ in 0..200 {
                let wheel = Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    source: egui::MouseWheelSource::Wheel,
                    delta: egui::vec2(0.0, -400.0),
                    phase: egui::TouchPhase::Move,
                    modifiers: Modifiers::NONE,
                };
                let t = Instant::now();
                w.frame(vec![Event::PointerMoved(at), wheel]);
                times.push(t.elapsed());
            }
            times.sort();
            eprintln!(
                "{mode:?}: first {first:?}, scrolling {:?} typical, {:?} worst",
                times[100], times[199]
            );
        }
    }

    #[test]
    fn the_row_of_the_cursor_is_scrolled_into_view() {
        let mut w = Win::new();
        let shows = |w: &Win, name: &str| {
            // Rows drawn last frame, by the cursor outline's own rule.
            let n = w.d.page_rows[&Side::Local];
            (n, w.d.cursor[&Side::Local].0 == name)
        };
        w.press(Key::End, Modifiers::NONE);
        let (rows, on) = shows(&w, "f199");
        assert!(on && rows > 5 && rows < 60, "{rows} rows a page");
        assert_eq!(w.d.scroll_to, None, "scrolled");
        w.press(Key::PageUp, Modifiers::NONE);
        let up = 199 - rows;
        assert!(shows(&w, &format!("f{up:03}")).1);
    }

    #[test]
    fn the_list_takes_the_focus_when_its_window_opens() {
        let focus = |w: &Win| w.ctx.memory(|m| m.focused());
        let list = Some(list_id(7, Side::Local));
        let mut w = Win::new();
        assert_eq!(focus(&w), list);
        // Behind another window whose button has the focus, then on top.
        let button = |w: &mut Win, top: bool| {
            let Win {
                ctx, s, d, tables, ..
            } = w;
            let places = Default::default();
            let shared = Shared {
                places: &places,
                clip: None,
                shelf: &[],
            };
            let mut id = egui::Id::NULL;
            let mut o = ctx.run_ui(egui::RawInput::default(), |ui| {
                let b = ui.button("Files");
                id = b.id;
                if !top {
                    b.request_focus();
                }
                window(ui, s, d, &shared, tables, top, &mut vec![], Instant::now());
            });
            o.textures_delta.clear();
            Some(id)
        };
        for _ in 0..3 {
            let b = button(&mut w, false);
            assert_eq!(focus(&w), b);
        }
        button(&mut w, true);
        assert_eq!(focus(&w), list);
        // The same for a window just opened.
        w.ctx.data_mut(|m| {
            m.remove::<(Option<egui::Id>, bool)>(egui::Id::unique(("files-focus", 7u64)));
        });
        let b = button(&mut w, true);
        w.ctx.memory_mut(|m| m.request_focus(b.unwrap()));
        w.ctx.data_mut(|m| {
            m.remove::<(Option<egui::Id>, bool)>(egui::Id::unique(("files-focus", 7u64)));
        });
        button(&mut w, true);
        assert_eq!(focus(&w), list);
        // Brought to the front by a click in its filter: that keeps it.
        button(&mut w, false);
        let filter = list_id(7, Side::Local).with("filter");
        w.ctx.memory_mut(|m| m.request_focus(filter));
        button(&mut w, true);
        assert_eq!(focus(&w), Some(filter));
    }

    #[test]
    fn keys_stay_out_of_text_fields_and_dialogs() {
        let (none, ctrl) = (Modifiers::NONE, Modifiers::COMMAND);
        let mut w = Win::new();
        w.press(Key::End, none);
        // Ctrl+F: typing goes to the filter, keys do nothing to the list.
        w.press(Key::F, ctrl);
        w.frame(vec![Event::Text("a.t".into())]);
        w.frame(vec![]);
        assert_eq!(w.d.local_filter, "a.t");
        assert!(w.press(Key::Delete, none).is_empty());
        assert!(w.press(Key::Backspace, none).is_empty());
        assert_eq!(w.d.local_filter, "a.");
        assert_eq!(w.picked(Side::Local), ["f199"]);
        // Escape leaves the field, clears the filter, then the selection.
        w.press(Key::Escape, none);
        assert_eq!(w.d.local_filter, "a.");
        w.press(Key::Escape, none);
        assert_eq!(w.d.local_filter, "");
        assert_eq!(w.picked(Side::Local), ["f199"]);
        w.press(Key::Escape, none);
        assert!(w.picked(Side::Local).is_empty());
        // A dialog is open: nothing, also not for Enter in it.
        w.press(Key::Home, none);
        w.d.show_opts = true;
        assert!(w.press(Key::Enter, none).is_empty());
        assert!(w.press(Key::F7, none).is_empty());
    }

    #[test]
    fn the_path_bar_opens_its_parts_and_becomes_a_text_box() {
        let (none, ctrl) = (Modifiers::NONE, Modifiers::COMMAND);
        let mut w = Win::new();
        w.s.local.back = vec!["/srv".into()];
        let click = |w: &mut Win, pos: egui::Pos2, button| {
            let e = |pressed| Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: none,
            };
            let mut m = w.frame(vec![Event::PointerMoved(pos)]);
            m.extend(w.frame(vec![e(true)]));
            m.extend(w.frame(vec![e(false)]));
            m
        };
        // The bar follows the five buttons; its first part is the root.
        let first = egui::PointerButton::Primary;
        let y = (20..160)
            .step_by(6)
            .map(|y| y as f32)
            .find(|y| {
                let m = click(&mut w, egui::pos2(18.0, *y), first);
                matches!(&m[..], [FmMsg::Go { back: true, .. }])
            })
            .expect("the Back button");
        let hits: Vec<String> = (60..560)
            .step_by(12)
            .flat_map(|x| {
                let m = click(&mut w, egui::pos2(x as f32, y), first);
                // Between two parts it became a text box: not what is asked here.
                w.d.edit_path.clear();
                w.frame(vec![]);
                m
            })
            .filter_map(|m| match m {
                FmMsg::Navigate { path, .. } => Some(path),
                _ => None,
            })
            .collect();
        let has = |p: &str| hits.iter().any(|h| h == p);
        let home = if cfg!(windows) {
            r"/home\me"
        } else {
            "/home/me"
        };
        assert!(
            has("/home") && (has("/home/me") || has(home)),
            "y {y}: {hits:?}"
        );
        // Beside them, or Ctrl+L: a text box, all of it selected.
        w.press(Key::Escape, none);
        w.d.edit_path.clear();
        w.frame(vec![]);
        w.press(Key::L, ctrl);
        assert!(w.d.edit_path.contains(&Side::Local));
        w.frame(vec![]);
        w.frame(vec![Event::Text("/etc".into())]);
        assert_eq!(w.d.local_path, "/etc");
        let m = w.press(Key::Enter, none);
        assert!(matches!(&m[..], [FmMsg::Navigate { path, .. }] if path == "/etc"));
        assert!(w.d.edit_path.is_empty());
        // Escape gives the folder shown back and goes nowhere.
        w.press(Key::L, ctrl);
        w.frame(vec![Event::Text("/oops".into())]);
        assert!(w.press(Key::Escape, none).is_empty());
        assert_eq!(w.d.local_path, "/home/me");
        assert!(w.d.edit_path.is_empty());
        // Keys, and the mouse's side buttons over the other pane.
        let m = w.press(Key::ArrowLeft, Modifiers::ALT);
        assert!(matches!(
            &m[..],
            [FmMsg::Go {
                back: true,
                side: Side::Local,
                ..
            }]
        ));
        let m = click(
            &mut w,
            egui::pos2(900.0, 400.0),
            egui::PointerButton::Extra2,
        );
        assert!(matches!(
            &m[..],
            [FmMsg::Go {
                back: false,
                side: Side::Remote,
                ..
            }]
        ));
    }

    impl Win {
        /// Where the row of a name was drawn, by clicking down the pane.
        fn row(&mut self, x: f32, side: Side, name: &str) -> egui::Pos2 {
            for y in (100..700).step_by(8) {
                let pos = egui::pos2(x, y as f32);
                self.button(pos, egui::PointerButton::Primary, true);
                self.button(pos, egui::PointerButton::Primary, false);
                if self.picked(side) == [name] {
                    return pos;
                }
            }
            panic!("no row {name}");
        }

        fn button(
            &mut self,
            pos: egui::Pos2,
            button: egui::PointerButton,
            pressed: bool,
        ) -> Vec<FmMsg> {
            let modifiers = Modifiers::NONE;
            let e = Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers,
            };
            self.frame(vec![Event::PointerMoved(pos), e])
        }

        fn drag(
            &mut self,
            from: egui::Pos2,
            to: egui::Pos2,
            button: egui::PointerButton,
        ) -> Vec<FmMsg> {
            self.button(from, button, true);
            for k in 1..=6 {
                let p = from.lerp(to, k as f32 / 6.0);
                self.frame(vec![Event::PointerMoved(p)]);
            }
            self.frame(vec![]);
            let mut m = self.button(to, button, false);
            m.extend(self.frame(vec![]));
            m
        }
    }

    #[test]
    fn dragging_copies_and_asks_with_the_right_button() {
        let (left, right) = (egui::PointerButton::Primary, egui::PointerButton::Secondary);
        let mut w = Win::new();
        let file = w.row(100.0, Side::Local, "a.txt");
        let docs = w.row(700.0, Side::Remote, "docs");
        let other = w.row(700.0, Side::Remote, "a.txt");
        // Onto the other list: the usual copy.
        let m = w.drag(file, other, left);
        assert!(
            matches!(
                &m[..],
                [FmMsg::Copy {
                    from: Side::Local,
                    ..
                }]
            ),
            "{m:?}"
        );
        // Onto a folder of it: into that folder.
        let m = w.drag(file, docs, left);
        assert!(
            matches!(&m[..], [FmMsg::Drop { into: Some(n), mv: false, .. }] if n == "docs"),
            "{m:?}"
        );
        assert!(w.d.drop_menu.is_none());
        // With the right button nothing happens before the menu's answer.
        assert!(w.drag(file, docs, right).is_empty());
        let m = w.d.drop_menu.clone().expect("the menu");
        assert_eq!((m.into.as_deref(), m.to), (Some("docs"), Side::Remote));
        w.press(Key::Escape, Modifiers::NONE);
        assert!(w.d.drop_menu.is_none());
        // Inside one pane it is always asked.
        let own = w.row(100.0, Side::Local, "docs");
        assert!(w.drag(file, own, left).is_empty());
        assert_eq!(w.d.drop_menu.take().unwrap().to, Side::Local);
    }

    #[test]
    fn the_clipboard_keys_and_files_from_outside() {
        let ctrl = Modifiers::COMMAND;
        let mut w = Win::new();
        w.press(Key::End, Modifiers::NONE);
        let m = w.frame(vec![Event::Copy]);
        assert!(matches!(&m[..], [FmMsg::Clip { cut: false, .. }]));
        let m = w.frame(vec![Event::Cut]);
        assert!(matches!(&m[..], [FmMsg::Clip { cut: true, .. }]));
        let v = |pressed, modifiers| Event::Key {
            key: Key::V,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        // Text on the clipboard: a paste, then the release says nothing more.
        let m = w.frame(vec![Event::Paste("x".into())]);
        assert!(matches!(&m[..], [FmMsg::Paste { .. }]));
        assert!(w.frame(vec![v(false, ctrl)]).is_empty());
        // Files: only the release arrives.
        let m = w.frame(vec![v(false, ctrl)]);
        assert!(matches!(&m[..], [FmMsg::Paste { .. }]), "{m:?}");
        // A plain v is a letter.
        w.frame(vec![v(true, Modifiers::NONE)]);
        assert!(w.frame(vec![v(false, Modifiers::NONE)]).is_empty());
        let m = w.press(Key::D, ctrl);
        assert!(matches!(&m[..], [FmMsg::Duplicate { .. }]));
        let m = w.press(Key::F5, Modifiers::SHIFT);
        assert!(matches!(&m[..], [FmMsg::MoveOver { .. }]));

        // Dropped files wait for the pointer, then go where it is.
        let docs = w.row(700.0, Side::Remote, "docs");
        w.frame(vec![Event::PointerGone]);
        let paths = std::sync::Arc::new(vec!["/tmp/x".to_string()]);
        let give = |w: &Win| {
            let paths = paths.clone();
            w.ctx
                .data_mut(|d| d.insert_temp(os_drop_id(), OsDrop { paths, frames: 0 }));
        };
        give(&w);
        for _ in 0..10 {
            assert!(w.frame(vec![]).is_empty());
        }
        let mut m = w.frame(vec![Event::PointerMoved(docs)]);
        for _ in 0..4 {
            m.extend(w.frame(vec![]));
        }
        assert!(
            matches!(&m[..], [FmMsg::DropFiles { to: Side::Remote, into: Some(n), .. }] if n == "docs"),
            "{m:?}"
        );
        // Not over a list: forgotten.
        w.frame(vec![Event::PointerMoved(egui::pos2(5.0, 5.0))]);
        give(&w);
        for _ in 0..10 {
            assert!(w.frame(vec![]).is_empty());
        }
        let m = w.frame(vec![Event::PointerMoved(docs)]);
        assert!(m.is_empty() && w.frame(vec![]).is_empty());
    }

    #[test]
    fn undo_keys_and_buttons() {
        let ctrl = Modifiers::COMMAND;
        let mut w = Win::new();
        assert!(matches!(&w.press(Key::Z, ctrl)[..], [FmMsg::Undo(7)]));
        assert!(matches!(&w.press(Key::Y, ctrl)[..], [FmMsg::Redo(7)]));
        let m = w.press(Key::Z, ctrl | Modifiers::SHIFT);
        assert!(matches!(&m[..], [FmMsg::Redo(7)]), "{m:?}");
        w.press(Key::End, Modifiers::NONE);
        let m = w.press(Key::Delete, Modifiers::SHIFT);
        let forever = OpKind::DeleteForever;
        assert!(matches!(&m[..], [FmMsg::Ask { op, .. }] if *op == forever));
    }

    #[test]
    fn batch_rename_previews_the_selection_it_was_opened_for() {
        let mut w = Win::new();
        let open = |w: &mut Win, names: &[&str]| {
            let items = names
                .iter()
                .map(|n| Entry {
                    name: n.to_string(),
                    ..Default::default()
                })
                .collect();
            w.s.dialog = Some(telepad_app::files::Dialog {
                side: Side::Local,
                dir: "/home/me".into(),
                kind: DialogKind::BatchRename { items },
                error: None,
                busy: false,
            });
        };
        let frame = |w: &mut Win, events: Vec<Event>| {
            let mut out = Vec::new();
            let mut texts = Vec::new();
            let Win {
                ctx, s, d, tables, ..
            } = w;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 800.0),
                )),
                events,
                ..Default::default()
            };
            let mut o = ctx.run_ui(input, |ui| batch_dialog(ui, s, d, tables, &mut out));
            for c in &o.shapes {
                if let egui::Shape::Text(t) = &c.shape {
                    let at = egui::Rect::from_min_size(t.pos, t.galley.size());
                    texts.push((t.galley.text().to_string(), at.center()));
                }
            }
            o.textures_delta.clear();
            (out, texts)
        };
        w.d.batch.prefix = "x-".into();
        open(&mut w, &["f001", "f002"]);
        let mut texts = Vec::new();
        for _ in 0..4 {
            texts = frame(&mut w, vec![]).1;
        }
        let has = |t: &[(String, egui::Pos2)], n: &str| t.iter().any(|(x, _)| x == n);
        assert!(has(&texts, "x-f001") && has(&texts, "x-f002"), "{texts:?}");
        // As many others in the same folder: their names, not the old ones.
        open(&mut w, &["f003", "f004"]);
        for _ in 0..2 {
            texts = frame(&mut w, vec![]).1;
        }
        assert!(has(&texts, "x-f003") && !has(&texts, "x-f001"));
        let click = |w: &mut Win, pos: egui::Pos2| {
            let e = |pressed| Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            frame(w, vec![Event::PointerMoved(pos)]);
            frame(w, vec![e(true)]);
            frame(w, vec![e(false)]).0
        };
        let button = |t: &[(String, egui::Pos2)]| {
            let f = |(x, p): &(String, egui::Pos2)| x.ends_with("Rename 2").then_some(*p);
            t.iter().find_map(f).expect("the button")
        };
        let m = click(&mut w, button(&texts));
        assert!(matches!(&m[..], [Msg::Files(FmMsg::Confirm(7))]), "{m:?}");
        // A conflict: said, and the button is dead.
        w.d.batch.prefix.clear();
        w.d.batch.find = "f00[34]".into();
        w.d.batch.regex = true;
        w.d.batch.replace = "f005".into();
        for _ in 0..2 {
            texts = frame(&mut w, vec![]).1;
        }
        assert!(has(&texts, "an item of this name exists"), "{texts:?}");
        let at = texts
            .iter()
            .find(|(x, _)| x.contains("Rename 0"))
            .unwrap()
            .1;
        assert!(click(&mut w, at).is_empty());
    }

    #[test]
    fn tab_and_shelf_keys() {
        let ctrl = Modifiers::COMMAND;
        let mut w = Win::new();
        let m = w.press(Key::T, ctrl);
        assert!(matches!(
            &m[..],
            [FmMsg::TabNew {
                path: None,
                show: true,
                ..
            }]
        ));
        assert!(matches!(
            &w.press(Key::W, ctrl)[..],
            [FmMsg::TabClose { .. }]
        ));
        w.press(Key::Home, Modifiers::NONE);
        w.press(Key::ArrowDown, Modifiers::NONE);
        let m = w.press(Key::Enter, ctrl);
        assert!(
            matches!(&m[..], [FmMsg::TabNew { path: Some(p), show: true, .. }] if p.ends_with("docs")),
            "{m:?}"
        );
        let m = w.press(Key::A, ctrl | Modifiers::SHIFT);
        assert!(matches!(&m[..], [FmMsg::ShelfAdd { .. }]));
    }

    #[test]
    fn space_opens_quick_look_and_its_keys_move_and_close() {
        let none = Modifiers::NONE;
        let mut w = Win::new();
        w.press(Key::Home, none);
        w.press(Key::ArrowDown, none);
        w.press(Key::ArrowDown, none);
        let m = w.press(Key::Space, none);
        assert!(
            matches!(&m[..], [FmMsg::PreviewOpen { name, quick: true, .. }] if name == "a.txt"),
            "{m:?}"
        );
        // Open: its own keys, not the list's.
        w.s.preview = Some(telepad_app::files::Preview {
            seq: 1,
            side: Side::Local,
            name: "a.txt".into(),
            path: "/home/me/a.txt".into(),
            is_dir: false,
            size: 5,
            mtime: None,
            quick: true,
            full: false,
            state: telepad_app::files::PvState::Loading,
        });
        w.frame(vec![]);
        let m = w.press(Key::ArrowDown, none);
        assert!(
            matches!(&m[..], [FmMsg::PreviewOpen { name, quick: true, .. }] if name == "f000"),
            "{m:?}"
        );
        let m = w.press(Key::Escape, none);
        assert!(matches!(&m[..], [FmMsg::PreviewClose(7)]), "{m:?}");
    }
}
