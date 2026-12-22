//! The dialogs of the file windows: new / rename / delete / properties /
//! permissions (#63), files that exist (#256), batch rename (#257), archives
//! (#258), Synchronize and Transfer settings (#131), favorites (#249) and
//! Quick Look (#252).

use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::radio::Radio;
use gpui_kit::component::{Disableable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_app::Drafts;
use telepad_app::files::{
    Dialog as Asked, DialogKind, FileDraft, FileSession, FmMsg, Mode, batch_preview, parse_mode,
};
use telepad_core::db::human_size;
use telepad_core::files::batch::{Case, Line, Place, Rules, State, ready};
use telepad_core::files::compare::SyncDir;
use telepad_core::files::ops::Measure;
use telepad_core::files::transfer::{Decision, Item as Copied, MAX_PARALLEL, TransferMode};
use telepad_core::files::{
    Entry, Kind as EntryKind, archive, checksum, perm_text, time_text, trash,
};

use crate::files::{Fms, fm, transfer_summary, where_text};
use crate::files_panel::check;
use crate::icons::{self, label};
use crate::menu::Item;
use crate::table::{Col, Kind, Table};
use crate::turn::Spinner;
use crate::ui::{Act, Dialog, P, copies, facts, tool, wrap};

fn on(d: &mut Drafts, id: u64, f: impl FnOnce(&mut FileDraft)) {
    if let Some(d) = d.files.get_mut(&id) {
        f(d);
    }
}

/// Every dialog the file windows ask for now.
pub fn dialogs(p: &P<'_>) -> Vec<Dialog> {
    let mut v = Vec::new();
    for s in p.m.files.iter().filter(|s| !s.background) {
        let Some(d) = p.d.files.get(&s.id) else {
            continue;
        };
        v.extend(quick_look(p, s));
        v.extend(exists(p, s));
        v.extend(s.dialog.as_ref().map(|a| match &a.kind {
            DialogKind::BatchRename { items } => batch(p, s, d, a, items),
            _ => operation(p, s, d, a),
        }));
        v.extend(sync(p, s, d));
        v.extend(options(p, s, d));
        v.extend(favorites(p, s, d));
    }
    v
}

fn quick_look(p: &P<'_>, s: &FileSession) -> Option<Dialog> {
    let x = s.preview.as_ref().filter(|x| x.quick)?;
    let view = p.cx.try_global::<Fms>()?.0.get(&s.id)?.read(p.cx);
    Some(
        Dialog::new(
            p,
            "quick-look",
            icons::EYE,
            "Quick Look  (arrows: next item, Space or Esc: close)",
            fm(FmMsg::PreviewClose(s.id)),
        )
        .width(1000.)
        .child(div().h(px(560.)).child(crate::preview::body(p, view, s, x))),
    )
}

// ------------------------------------------------------- files that exist

fn decision_hint(d: Decision) -> &'static str {
    match d {
        Decision::Overwrite => "Replace the existing file",
        Decision::Skip => "Leave the existing file, do not copy this one",
        Decision::NewerOnly => "Replace the existing file only when the new one is newer",
        Decision::KeepBoth => "Copy it beside the existing one as name (2).ext",
    }
}

/// The overwrite question (#256): every file that exists, a choice each and
/// one for all.
fn exists(p: &P<'_>, s: &FileSession) -> Option<Dialog> {
    let id = s.id;
    let a = s.ask.as_ref()?;
    let t = s.transfer(a.transfer)?;
    let choice = |i: usize| t.decisions.get(&i).copied().unwrap_or(Decision::Skip);
    let all = Decision::ALL.into_iter().map(|x| {
        Radio::new(x.title())
            .label(x.title())
            .tooltip(decision_hint(x))
            .checked(a.conflicts.iter().all(|&i| choice(i) == x))
            .on_click({
                let send = p.sends(fm(FmMsg::AskAll { id, decision: x }));
                move |_, _, cx| send(cx)
            })
    });
    let cells = a
        .conflicts
        .iter()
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
    let rows: Vec<(usize, Decision)> = a.conflicts.iter().map(|&i| (i, choice(i))).collect();
    let table = Table::new(
        p,
        format!("files-ask:{id}"),
        "Existing files",
        vec![
            Col::new("File").grow(),
            Col::new("New size"),
            Col::new("New modified (UTC)").mono(),
            Col::new("Existing size"),
            Col::new("Existing modified (UTC)").mono(),
            Col::new("Do").width(130.),
        ],
        cells,
    )
    .kind(Kind::Fill)
    .row_h(30.)
    .cell(move |row, col, p| {
        let &(item, now) = rows.get(row)?;
        (col == 5).then(|| {
            let items = Decision::ALL
                .into_iter()
                .map(|x| {
                    let m = FmMsg::AskRow {
                        id,
                        item,
                        decision: x,
                    };
                    Item::check(p, x.title(), x == now, fm(m))
                })
                .collect();
            p.choice(("do", item), now.title(), items)
                .small()
                .into_any_element()
        })
    });
    let over = a
        .conflicts
        .iter()
        .any(|&i| choice(i) == Decision::Overwrite);
    let act = if over { Act::Danger } else { Act::Add };
    Some(
        Dialog::new(
            p,
            "files-ask",
            icons::WARNING,
            format!("{} file(s) exist already", a.conflicts.len()),
            fm(FmMsg::AskCancel(id)),
        )
        .width(880.)
        .child(p.mono(t.title.clone()).text_color(p.weak()))
        .child(wrap().child("For all of them").children(all))
        .child(div().h(px(320.)).child(table))
        .child(
            wrap()
                .child(
                    p.act("start", act, icons::PLAY, "Start")
                        .on_click(p.send(fm(FmMsg::AskStart(id)))),
                )
                .child(
                    p.button("no", icons::X, "Cancel transfer")
                        .on_click(p.send(fm(FmMsg::AskCancel(id)))),
                ),
        ),
    )
}

// ------------------------------------------------------------- operations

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

/// OK in its colour, a spinner while it works, Cancel.
fn buttons(p: &P<'_>, id: u64, busy: bool, ok: &str, act: Act) -> Div {
    let glyph = match act {
        Act::Danger => icons::TRASH,
        _ => icons::CHECK,
    };
    wrap()
        .child(
            p.act("ok", act, glyph, ok)
                .disabled(busy)
                .on_click(p.send(fm(FmMsg::Confirm(id)))),
        )
        .when(busy, |b| b.child(Spinner::new()))
        .child(
            p.button("cancel", icons::X, "Cancel")
                .disabled(busy)
                .on_click(p.send(fm(FmMsg::CloseDialog(id)))),
        )
}

fn scroll(id: &'static str, h: f32, rows: impl IntoIterator<Item = AnyElement>) -> AnyElement {
    div()
        .id(id)
        .max_h(px(h))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .children(rows)
        .into_any_element()
}

fn first_names<'a>(names: impl ExactSizeIterator<Item = &'a str>) -> String {
    let more = names.len().saturating_sub(4);
    let v: Vec<&str> = names.take(4).collect();
    let more = if more > 0 {
        format!(" and {more} more")
    } else {
        String::new()
    };
    format!("{}{more}", v.join(", "))
}

fn operation(p: &P<'_>, s: &FileSession, d: &FileDraft, a: &Asked) -> Dialog {
    let id = s.id;
    let place = where_text(s, a.side);
    let (glyph, title, body) = match &a.kind {
        DialogKind::NewFolder
        | DialogKind::NewFile
        | DialogKind::Rename { .. }
        | DialogKind::MoveToNew { .. } => named(p, id, d, a, &place),
        DialogKind::Delete {
            items,
            measure,
            forever,
            refused,
        } => delete(p, s, a, &place, items, measure.as_ref(), *forever, refused),
        DialogKind::MoveFolders(r) => {
            let from = if r.from == telepad_core::config::LOCAL_ALIAS {
                "this computer"
            } else {
                &r.from
            };
            let rows = r.sources.iter().map(|(path, dir)| {
                let glyph = if *dir { icons::FOLDER } else { icons::FILE };
                label(glyph, path.clone()).into_any_element()
            });
            (
                icons::ARROW_RIGHT,
                format!("Move {} item(s)?", r.sources.len()),
                vec![
                    scroll("move-list", 220., rows),
                    div()
                        .child(format!("from {from}, folders with everything in them, to"))
                        .into_any_element(),
                    p.mono(format!("{} on {place}", r.dest)).into_any_element(),
                    buttons(p, id, a.busy, "Move", Act::Edit).into_any_element(),
                ],
            )
        }
        DialogKind::Properties {
            item,
            path,
            measure,
            sums,
            summing,
        } => {
            let sums = sums.as_ref();
            properties(
                p,
                id,
                d,
                &place,
                item,
                path,
                measure.as_ref(),
                sums,
                *summing,
            )
        }
        DialogKind::Permissions { items } => permissions(p, id, d, a, &place, items),
        DialogKind::Compress { items } => compress(p, id, d, a, &place, items),
        DialogKind::ArchivePassword { name } => (
            icons::LOCK,
            "Password".into(),
            vec![
                div()
                    .child(format!(
                        "{name} is encrypted. Its password is used for this extraction only and \
                         never stored."
                    ))
                    .into_any_element(),
                p.field("archive-pass", d.archive_password.expose(), move |d, t| {
                    on(d, id, |d| d.archive_password.set(t));
                })
                .masked()
                .focused()
                .on_enter(enter(p, id))
                .into_any_element(),
                buttons(p, id, a.busy, "Extract", Act::Add).into_any_element(),
            ],
        ),
        DialogKind::ArchiveExisting {
            existing,
            files,
            bytes,
        } => archive_exists(p, id, a, existing, *files, *bytes),
        DialogKind::BatchRename { .. } => (icons::EDIT, String::new(), Vec::new()),
    };
    Dialog::new(p, "files-dialog", glyph, title, fm(FmMsg::CloseDialog(id)))
        .width(500.)
        .children(body)
        .children(a.error.as_ref().map(|e| p.danger(e.to_string())))
}

type Body = (&'static str, String, Vec<AnyElement>);

fn enter(p: &P<'_>, id: u64) -> impl Fn(&mut App) + 'static {
    let send = p.sends(fm(FmMsg::Confirm(id)));
    move |cx| send(cx)
}

/// New folder / New file / Rename / Move to new folder: one name.
fn named(p: &P<'_>, id: u64, d: &FileDraft, a: &Asked, place: &str) -> Body {
    let (glyph, title, ok, act) = match &a.kind {
        DialogKind::MoveToNew { .. } => (icons::FOLDER, "Move to new folder", "Move", Act::Edit),
        DialogKind::NewFolder => (icons::FOLDER, "New folder", "Create", Act::Add),
        DialogKind::NewFile => (icons::FILE, "New file", "Create", Act::Add),
        _ => (icons::EDIT, "Rename", "Rename", Act::Edit),
    };
    let note = match &a.kind {
        DialogKind::Rename { from } => Some(format!("Old name: {from}")),
        DialogKind::MoveToNew { items } => Some(format!("{} item(s) go into it", items.len())),
        _ => None,
    };
    let mut v = vec![
        p.mono(format!("in {} on {place}", a.dir))
            .text_color(p.weak())
            .into_any_element(),
    ];
    v.extend(note.map(|n| div().child(n).into_any_element()));
    v.push(
        p.field("name", &d.name, move |d, t| on(d, id, |d| d.name = t))
            .placeholder("name")
            .focused()
            .on_enter(enter(p, id))
            .into_any_element(),
    );
    v.push(buttons(p, id, a.busy, ok, act).into_any_element());
    (glyph, title.into(), v)
}

#[allow(clippy::too_many_arguments)]
fn delete(
    p: &P<'_>,
    s: &FileSession,
    a: &Asked,
    place: &str,
    items: &[Entry],
    measure: Option<&Result<Vec<Measure>, String>>,
    forever: bool,
    refused: &[String],
) -> Body {
    let bin = trash::NAME;
    let n = items.len();
    let title = match (refused.is_empty(), forever) {
        (false, _) => format!("{n} item(s) cannot go to the {bin}"),
        (_, true) => format!("Delete {n} item(s) for good?"),
        _ => format!("Move {n} item(s) to the {bin}?"),
    };
    let rows = items.iter().enumerate().map(|(i, e)| {
        let glyph = if e.kind == EntryKind::Dir {
            icons::FOLDER
        } else {
            icons::FILE
        };
        let size = match measure {
            Some(Ok(m)) => p
                .note(m.get(i).map(measure_text).unwrap_or_default())
                .into_any_element(),
            Some(Err(e)) => p.danger(e.to_string()).into_any_element(),
            None => Spinner::new().into_any_element(),
        };
        div()
            .flex()
            .justify_between()
            .gap_4()
            .pr_3()
            .child(label(glyph, e.name.clone()))
            .child(size)
            .into_any_element()
    });
    let mut v = vec![
        div()
            .child(format!("in {} on {place}", a.dir))
            .into_any_element(),
        scroll("delete-list", 220., rows),
    ];
    if let Some(Ok(m)) = measure {
        let files: u64 = m.iter().map(|x| x.files).sum();
        let bytes: u64 = m.iter().map(|x| x.bytes).sum();
        let more = if m.iter().any(|x| x.partial) {
            "at least "
        } else {
            ""
        };
        v.push(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(format!(
                    "Total: {more}{files} file(s), {}",
                    human_size(bytes)
                ))
                .into_any_element(),
        );
    }
    v.extend(
        refused
            .iter()
            .map(|r| div().text_size(px(12.)).child(r.clone()).into_any_element()),
    );
    if forever {
        let why = if s.local_side(a.side) {
            "They are deleted for good: this cannot be undone.".to_string()
        } else {
            format!("There is no recycle bin on {place}: this cannot be undone.")
        };
        v.push(p.danger(why).into_any_element());
    } else if trash::CAN_RESTORE {
        v.push(p.note("Undo brings them back (Ctrl+Z).").into_any_element());
    }
    let ok = if forever { "Delete for good" } else { "Delete" };
    v.push(buttons(p, s.id, a.busy, ok, Act::Danger).into_any_element());
    (icons::TRASH, title, v)
}

type Sums = Result<checksum::Sums, String>;

#[allow(clippy::too_many_arguments)]
fn properties(
    p: &P<'_>,
    id: u64,
    d: &FileDraft,
    place: &str,
    item: &Entry,
    path: &str,
    measure: Option<&Result<Measure, String>>,
    sums: Option<&Sums>,
    summing: bool,
) -> Body {
    let text = |t: String| div().child(t).into_any_element();
    let kind = match (item.kind, item.link_dir) {
        (EntryKind::Dir, _) => "Folder",
        (EntryKind::Link, true) => "Link to a folder",
        (EntryKind::Link, false) => "Link",
        (EntryKind::File, _) => "File",
        (EntryKind::Other, _) => "Other (device, socket, pipe)",
    };
    let mut rows = vec![
        ("Where".into(), text(place.to_string())),
        ("Type".into(), text(kind.into())),
        (
            "Size".into(),
            match measure {
                Some(Ok(m)) => text(measure_text(m)),
                Some(Err(e)) => p.danger(e.to_string()).into_any_element(),
                None => Spinner::new().into_any_element(),
            },
        ),
        ("Modified (UTC)".into(), text(time_text(item.mtime))),
    ];
    if let Some(m) = item.perm {
        let t = format!("{} ({:o})", perm_text(Some(m)), m & 0o7777);
        rows.push(("Permissions".into(), p.mono(t).into_any_element()));
    }
    if !item.owner.is_empty() {
        rows.push(("Owner".into(), text(item.owner.clone())));
    }
    let mut v = vec![
        p.mono(path.to_string()).into_any_element(),
        facts(rows).into_any_element(),
    ];
    if item.kind == EntryKind::File {
        v.extend(checksums(p, id, d, sums, summing));
    }
    v.push(
        wrap()
            .child(
                p.button("close", icons::X, "Close")
                    .on_click(p.send(fm(FmMsg::CloseDialog(id)))),
            )
            .into_any_element(),
    );
    (icons::INFO, item.name.clone(), v)
}

/// The checksum part of Properties (#259): made on a click, Copy, and a box
/// for the value expected.
fn checksums(
    p: &P<'_>,
    id: u64,
    d: &FileDraft,
    sums: Option<&Sums>,
    summing: bool,
) -> Vec<AnyElement> {
    let run = || p.send(fm(FmMsg::Checksum(id)));
    match sums {
        None if summing => vec![
            wrap()
                .child(Spinner::new())
                .child("Reading the file for its checksums…")
                .into_any_element(),
        ],
        None => vec![
            wrap()
                .child(
                    p.button("sums", icons::SHIELD, "Checksums (SHA-256, MD5)")
                        .tooltip(
                            "Reads the whole file; on a host with sha256sum / md5sum, or over \
                             SFTP",
                        )
                        .on_click(run()),
                )
                .into_any_element(),
        ],
        Some(Err(e)) => vec![
            wrap()
                .child(p.danger(e.to_string()))
                .child(
                    p.button("sums", icons::REFRESH, "Try again")
                        .on_click(run()),
                )
                .into_any_element(),
        ],
        Some(Ok(x)) => {
            let line = |name: &'static str, v: &String| {
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().w(px(64.)).flex_none().child(name))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(p.mono(v.clone()).text_size(px(12.))),
                    )
                    .child(
                        tool(name, icons::COPY, format!("Copy the {name}"))
                            .on_click(copies(v.clone())),
                    )
                    .into_any_element()
            };
            vec![
                line("SHA-256", &x.sha256),
                line("MD5", &x.md5),
                p.note(format!("Made by {}", x.how))
                    .text_size(px(12.))
                    .into_any_element(),
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child("Expected")
                    .child(
                        div().flex_1().child(
                            p.field("expected", &d.expected_sum, move |d, t| {
                                on(d, id, |d| d.expected_sum = t);
                            })
                            .placeholder("paste a SHA-256 or MD5")
                            .mono(),
                        ),
                    )
                    .children(x.check(&d.expected_sum).map(|ok| check(p, ok)))
                    .into_any_element(),
            ]
        }
    }
}

fn permissions(p: &P<'_>, id: u64, d: &FileDraft, a: &Asked, place: &str, items: &[Entry]) -> Body {
    let mode = parse_mode(&d.mode_text).unwrap_or(d.mode);
    let cell = |c: AnyElement| div().w(px(90.)).child(c);
    let head = ["", "Read", "Write", "Execute"].map(|t| {
        cell(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(t)
                .into_any_element(),
        )
    });
    let rows = [("Owner", 6), ("Group", 3), ("Others", 0)].map(|(who, shift)| {
        let boxes = [(4u32, "read"), (2, "write"), (1, "execute")].map(|(bit, what)| {
            let b = bit << shift;
            cell(
                Checkbox::new(SharedString::from(format!("{who} {what}")))
                    .checked(mode & b != 0)
                    .on_click(p.edit(move |d, yes: &bool| {
                        on(d, id, |d| {
                            d.mode = if *yes { mode | b } else { mode & !b };
                            d.mode_text = format!("{:o}", d.mode);
                        });
                    }))
                    .into_any_element(),
            )
        });
        div()
            .flex()
            .child(cell(div().child(who).into_any_element()))
            .children(boxes)
    });
    let mut v = vec![
        p.mono(format!(
            "{} on {place}",
            first_names(items.iter().map(|e| e.name.as_str()))
        ))
        .into_any_element(),
        div().flex().children(head).into_any_element(),
    ];
    v.extend(rows.map(IntoElement::into_any_element));
    v.push(
        wrap()
            .child("Octal")
            .child(
                div().w(px(80.)).child(
                    p.field("octal", &d.mode_text, move |d, t| {
                        on(d, id, |d| d.mode_text = t);
                    })
                    .mono()
                    .on_enter(enter(p, id)),
                ),
            )
            .children(
                parse_mode(&d.mode_text).map(|m| p.mono(perm_text(Some(m))).text_color(p.weak())),
            )
            .into_any_element(),
    );
    if items.iter().any(|e| e.kind == EntryKind::Dir) {
        v.push(
            Checkbox::new("recursive")
                .label("Also everything inside the folders")
                .tooltip(
                    "Folders inside get this mode plus x wherever r is set, so they stay \
                     openable. Files inside get its read / write bits; x only where they already \
                     had it; never setuid / setgid / sticky. Links are not changed.",
                )
                .checked(d.recursive)
                .on_click(p.edit(move |d, yes: &bool| on(d, id, |d| d.recursive = *yes)))
                .into_any_element(),
        );
    }
    v.push(
        p.note("Only what the login user owns can be changed (no sudo).")
            .text_size(px(12.))
            .into_any_element(),
    );
    v.push(buttons(p, id, a.busy, "Apply", Act::Edit).into_any_element());
    (icons::LOCK, "Permissions".into(), v)
}

fn compress(p: &P<'_>, id: u64, d: &FileDraft, a: &Asked, place: &str, items: &[String]) -> Body {
    let kinds = [("zip", false), ("tar.gz", true)].map(|(name, tar)| {
        Radio::new(name)
            .label(name)
            .checked(d.compress_tar == tar)
            .on_click(p.edit(move |d, _: &bool| on(d, id, |d| d.compress_tar = tar)))
    });
    let ext = if d.compress_tar { ".tar.gz" } else { ".zip" };
    let v = vec![
        p.mono(format!(
            "{} on {place}",
            first_names(items.iter().map(String::as_str))
        ))
        .into_any_element(),
        wrap().children(kinds).into_any_element(),
        div()
            .flex()
            .items_center()
            .gap_2()
            .child("Name")
            .child(
                div().flex_1().child(
                    p.field("archive-name", &d.name, move |d, t| {
                        on(d, id, |d| d.name = t);
                    })
                    .focused()
                    .on_enter(enter(p, id)),
                ),
            )
            .child(p.note(ext))
            .into_any_element(),
        p.note("Written next to them through a .telepad-part file; links are left out and listed.")
            .text_size(px(12.))
            .into_any_element(),
        buttons(p, id, a.busy, "Compress", Act::Add).into_any_element(),
    ];
    (icons::ARROW_LINE_UP, "Compress".into(), v)
}

fn archive_exists(
    p: &P<'_>,
    id: u64,
    a: &Asked,
    existing: &[String],
    files: usize,
    bytes: u64,
) -> Body {
    let line = |t: String| p.mono(t).text_size(px(12.)).into_any_element();
    let more = existing.len().saturating_sub(200);
    let rows = existing
        .iter()
        .take(200)
        .cloned()
        .chain((more > 0).then(|| format!("and {more} more")))
        .map(line);
    let answer = |key: &'static str, decision| {
        let b = match decision {
            Some(archive::Decision::Overwrite) => p.act(key, Act::Danger, icons::SAVE, key),
            None => p.button(key, icons::X, key),
            _ => p.button(key, icons::CHECK, key),
        };
        b.on_click(p.send(fm(FmMsg::ArchiveDecide { id, decision })))
    };
    let v = vec![
        div()
            .child(format!(
                "{} of the {files} file(s) ({}) are in {} already:",
                existing.len(),
                human_size(bytes),
                a.dir
            ))
            .into_any_element(),
        scroll("exist-list", 160., rows),
        wrap()
            .child(answer("Overwrite", Some(archive::Decision::Overwrite)))
            .child(answer("Skip them", Some(archive::Decision::Skip)))
            .child(answer("Newer only", Some(archive::Decision::NewerOnly)))
            .child(answer("Cancel", None))
            .into_any_element(),
    ];
    (icons::WARNING, "Files exist".into(), v)
}

// ------------------------------------------------------------ batch rename

/// Batch rename (#257): the rules on top, old and new names below.
fn batch(p: &P<'_>, s: &FileSession, d: &FileDraft, a: &Asked, items: &[Entry]) -> Dialog {
    let id = s.id;
    let b = &d.batch;
    let rule = move |d: &mut Drafts, f: &dyn Fn(&mut Rules)| on(d, id, |d| f(&mut d.batch));
    let text = |key: &'static str, v: &str, w: f32, set: fn(&mut Rules, String)| {
        div().w(px(w)).child(p.field(key, v, move |d, t| {
            rule(d, &|r| set(r, t.clone()));
        }))
    };
    let check = |name: &'static str, on: bool, set: fn(&mut Rules, bool)| {
        Checkbox::new(name)
            .label(name)
            .checked(on)
            .on_click(p.edit(move |d, yes: &bool| rule(d, &|r| set(r, *yes))))
    };
    let radio =
        |key: &'static str, name: &'static str, on: bool, off: bool, set: fn(&mut Rules)| {
            Radio::new(key)
                .label(name)
                .checked(on)
                .disabled(off)
                .on_click(p.edit(move |d, _: &bool| rule(d, &set)))
        };
    let number = |key: &'static str, v: String, set: fn(&mut Rules, &str)| {
        div().w(px(60.)).child(
            p.field(key, &v, move |d, t| rule(d, &|r| set(r, &t)))
                .lazy(),
        )
    };
    let row = |name: AnyElement, fields: Div| {
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().w(px(130.)).flex_none().child(name))
            .child(fields)
    };
    let plain = |t: &'static str| div().child(t).into_any_element();
    let rules = [
        row(
            plain("Find"),
            wrap()
                .child(text("find", &b.find, 180., |r, t| r.find = t))
                .child("replace with")
                .child(text("replace", &b.replace, 180., |r, t| r.replace = t))
                .child(check("Regex", b.regex, |r, on| r.regex = on).tooltip(
                    "A regular expression; $1 or ${1} in the replacement is its first group",
                ))
                .child(check("Match case", b.match_case, |r, on| r.match_case = on)),
        ),
        row(
            plain("Letters"),
            wrap()
                .child(radio(
                    "keep",
                    "as they are",
                    b.case == Case::Keep,
                    false,
                    |r| r.case = Case::Keep,
                ))
                .child(radio(
                    "lower",
                    "lower case",
                    b.case == Case::Lower,
                    false,
                    |r| r.case = Case::Lower,
                ))
                .child(radio(
                    "upper",
                    "UPPER CASE",
                    b.case == Case::Upper,
                    false,
                    |r| r.case = Case::Upper,
                )),
        ),
        row(
            plain("Add before"),
            wrap()
                .child(text("prefix", &b.prefix, 180., |r, t| r.prefix = t))
                .child("add after")
                .child(text("suffix", &b.suffix, 180., |r, t| r.suffix = t)),
        ),
        row(
            check("Date modified", b.date, |r, on| r.date = on).into_any_element(),
            wrap()
                .child(radio(
                    "date-b",
                    "before the name",
                    b.date_place == Place::Before,
                    !b.date,
                    |r| r.date_place = Place::Before,
                ))
                .child(radio(
                    "date-a",
                    "after it",
                    b.date_place == Place::After,
                    !b.date,
                    |r| r.date_place = Place::After,
                )),
        ),
        row(
            check("Number", b.number, |r, on| r.number = on).into_any_element(),
            wrap()
                .when(b.number, |w| {
                    w.child("from")
                        .child(number("start", b.start.to_string(), |r, t| {
                            r.start = t.trim().parse().unwrap_or(r.start);
                        }))
                        .child("digits")
                        .child(number("digits", b.width.to_string(), |r, t| {
                            r.width = t.trim().parse().unwrap_or(r.width).clamp(1, 12);
                        }))
                })
                .child(radio(
                    "number-b",
                    "before the name",
                    b.number_place == Place::Before,
                    !b.number,
                    |r| r.number_place = Place::Before,
                ))
                .child(radio(
                    "number-a",
                    "after it",
                    b.number_place == Place::After,
                    !b.number,
                    |r| r.number_place = Place::After,
                )),
        ),
        row(
            plain("Separator"),
            wrap()
                .child(text("sep", &b.separator, 50., |r, t| r.separator = t))
                .child(
                    check("Also change the extension", b.extension, |r, on| {
                        r.extension = on
                    })
                    .tooltip("Otherwise the part after the last dot of a file stays"),
                )
                .child(
                    p.button("clear-rules", icons::ERASER, "Clear rules")
                        .small()
                        .on_click(p.edit(move |d, _: &ClickEvent| {
                            rule(d, &|r| *r = Rules::default());
                        })),
                ),
        ),
    ];
    let lines = batch_preview(s, d).unwrap_or_else(|| Ok(Vec::new()));
    let none = Vec::new();
    let list: &Vec<Line> = lines.as_ref().unwrap_or(&none);
    let bad = list.iter().filter(|l| l.state.conflict()).count();
    let n = list.iter().filter(|l| l.state == State::Renamed).count();
    let say = match &lines {
        Err(e) => p.danger(format!("Find: {e}")),
        Ok(_) if bad > 0 => p.danger(format!("{bad} name(s) are not possible")),
        Ok(_) => p.note(format!("{n} of {} items get a new name", items.len())),
    };
    let cells = list
        .iter()
        .map(|l| vec![l.from.clone(), l.to.clone(), l.state.text()])
        .collect();
    // Of a line: not possible, unchanged.
    let marks: Vec<(bool, bool, String, String)> = list
        .iter()
        .map(|l| {
            let same = l.state == State::Unchanged;
            (l.state.conflict(), same, l.to.clone(), l.state.text())
        })
        .collect();
    let table = Table::new(
        p,
        format!("files-batch:{id}"),
        "Batch rename",
        vec![
            Col::new("Old name").grow(),
            Col::new("New name").grow(),
            Col::new("Note"),
        ],
        cells,
    )
    .kind(Kind::Fill)
    .cell(move |row, col, p| {
        let (bad, same, to, note) = marks.get(row)?;
        let text = match col {
            1 => to,
            2 => note,
            _ => return None,
        };
        match (bad, same) {
            (true, _) => Some(p.danger(text.clone()).into_any_element()),
            (_, true) => Some(p.note(text.clone()).into_any_element()),
            _ => None,
        }
    });
    let ok = !a.busy && lines.is_ok() && ready(list);
    Dialog::new(
        p,
        "files-batch",
        icons::EDIT,
        format!("Rename {} items", items.len()),
        fm(FmMsg::CloseDialog(id)),
    )
    .width(800.)
    .child(
        p.mono(format!("in {} on {}", a.dir, where_text(s, a.side)))
            .text_color(p.weak()),
    )
    .children(rules)
    .child(say)
    .child(div().h(px(260.)).child(table))
    .children(a.error.as_ref().map(|e| p.danger(e.to_string())))
    .child(
        wrap()
            .when(a.busy, |b| b.child(Spinner::new()))
            .child(
                p.act("ok", Act::Edit, icons::EDIT, &format!("Rename {n}"))
                    .disabled(!ok)
                    .on_click(p.send(fm(FmMsg::Confirm(id)))),
            )
            .child(
                p.button("cancel", icons::X, "Cancel")
                    .disabled(a.busy)
                    .on_click(p.send(fm(FmMsg::CloseDialog(id)))),
            ),
    )
}

// ------------------------------------------- synchronize, settings, favorites

/// Synchronize (#131): direction and depth, a preview of every change, Run.
fn sync(p: &P<'_>, s: &FileSession, d: &FileDraft) -> Option<Dialog> {
    let id = s.id;
    let v = s.sync.as_ref()?;
    let right = where_text(s, telepad_app::files::Side::Remote);
    // The preview no longer matches a changed form: planned again.
    let again = v.plan.is_some();
    let core = p.core.clone();
    let change = move |f: Box<dyn Fn(&mut FileDraft)>, cx: &mut App| {
        core.update(cx, |c, cx| {
            on(&mut c.state.drafts, id, |d| f(d));
            if again {
                c.send(fm(FmMsg::SyncPreview(id)), cx);
            } else {
                cx.notify();
            }
        });
    };
    let dirs = SyncDir::ALL.into_iter().map(|x| {
        let change = change.clone();
        Radio::new(x.title())
            .label(x.title())
            .checked(d.sync.dir == x)
            .on_click(move |_, _, cx| change(Box::new(move |d| d.sync.dir = x), cx))
    });
    let (rec, del) = (change.clone(), change.clone());
    let info = |t: String| p.note(t);
    let lines = |p: &P<'_>, list: &[Copied], arrow: &str| -> Vec<AnyElement> {
        list.iter()
            .map(|it| {
                let what = if it.exists.is_some() {
                    "replace"
                } else {
                    "copy"
                };
                p.mono(format!("{arrow} {what}  {}", it.label))
                    .text_size(px(12.))
                    .into_any_element()
            })
            .collect()
    };
    let body = match (&v.plan, v.busy) {
        (_, true) => wrap()
            .child(Spinner::new())
            .child("Comparing the folders…")
            .into_any_element(),
        (None, false) => info("Preview first: nothing changes until you click Synchronize.".into())
            .into_any_element(),
        (Some(Err(e)), false) => p.danger(e.to_string()).into_any_element(),
        (Some(Ok(x)), false) if x.is_empty() => {
            label(icons::CHECK, "The folders are already in sync.").into_any_element()
        }
        (Some(Ok(x)), false) => {
            let files = |v: &[Copied]| v.iter().filter(|i| !i.is_dir).count();
            let gone = |label: &str, side: &str| {
                p.danger(format!("× delete on the {side}  {label}"))
                    .text_size(px(12.))
                    .into_any_element()
            };
            let mut rows = lines(p, &x.upload, "→");
            rows.extend(lines(p, &x.download, "←"));
            rows.extend(x.delete_left.iter().map(|g| gone(&g.label, "left")));
            rows.extend(x.delete_right.iter().map(|g| gone(&g.label, "right")));
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(format!(
                    "{} file(s) left → right, {} right → left, {} delete(s)",
                    files(&x.upload),
                    files(&x.download),
                    x.delete_left.len() + x.delete_right.len()
                ))
                .child(scroll("sync-list", 260., rows))
                .into_any_element()
        }
    };
    let plan = v.plan.as_ref().and_then(|x| x.as_ref().ok());
    let can = !v.busy && plan.is_some_and(|x| !x.is_empty());
    let deletes = plan.is_some_and(|x| !x.delete_left.is_empty() || !x.delete_right.is_empty());
    let act = if deletes { Act::Danger } else { Act::Add };
    Some(
        Dialog::new(
            p,
            "files-sync",
            icons::SYNC,
            "Synchronize",
            fm(FmMsg::SyncClose(id)),
        )
        .width(640.)
        .child(facts(vec![
            (
                "Left (this computer)".into(),
                p.mono(v.left.clone()).into_any_element(),
            ),
            (
                format!("Right ({right})").into(),
                p.mono(v.right.clone()).into_any_element(),
            ),
        ]))
        .child(wrap().children(dirs))
        .child(
            Checkbox::new("sync-deep")
                .label("Also the folders inside (recursive)")
                .checked(d.sync.recursive)
                .on_click(move |yes, _, cx| {
                    let yes = *yes;
                    rec(Box::new(move |d| d.sync.recursive = yes), cx);
                }),
        )
        .child(
            Checkbox::new("sync-delete")
                .label("Delete files the source does not have")
                .tooltip("Off by default; never for both ways. Every delete is listed below first.")
                .checked(d.sync.delete)
                .disabled(d.sync.dir == SyncDir::Both)
                .on_click(move |yes, _, cx| {
                    let yes = *yes;
                    del(Box::new(move |d| d.sync.delete = yes), cx);
                }),
        )
        .child(info(format!("Transfer settings: {}", transfer_summary(&s.opts))).text_size(px(12.)))
        .child(body)
        .child(
            wrap()
                .child(
                    p.button("preview", icons::SEARCH, "Preview")
                        .disabled(v.busy)
                        .on_click(p.send(fm(FmMsg::SyncPreview(id)))),
                )
                .child(
                    p.act("run", act, icons::SYNC, "Synchronize")
                        .disabled(!can)
                        .on_click(p.send(fm(FmMsg::SyncRun(id)))),
                )
                .child(
                    p.button("cancel", icons::X, "Cancel")
                        .on_click(p.send(fm(FmMsg::SyncClose(id)))),
                ),
        ),
    )
}

/// Transfer settings (#131): mode, new and updated only, excluded folders.
fn options(p: &P<'_>, s: &FileSession, d: &FileDraft) -> Option<Dialog> {
    if !d.show_opts {
        return None;
    }
    let id = s.id;
    let f = &d.opts_form;
    let bold = |t: &'static str| div().font_weight(FontWeight::SEMIBOLD).child(t);
    let modes = TransferMode::ALL.into_iter().map(|m| {
        let hint = match m {
            TransferMode::Default => {
                "text for known text files (.txt, .conf, .sh, .php, .json …), binary for the rest"
            }
            TransferMode::Text => {
                "every file as text: line endings become the target's (CRLF on Windows, LF on \
                 hosts)"
            }
            TransferMode::Binary => "bytes unchanged",
        };
        div()
            .flex()
            .gap_2()
            .child(
                Radio::new(m.title())
                    .label(m.title())
                    .checked(f.mode == m)
                    .on_click(p.edit(move |d, _: &bool| on(d, id, |d| d.opts_form.mode = m))),
            )
            .child(p.note(hint).text_size(px(12.)))
    });
    let sftp = s.mode != Mode::Fallback;
    let need = "Needs SFTP on the host";
    Some(
        Dialog::new(
            p,
            "files-options",
            icons::FUNNEL,
            "Transfer settings",
            fm(FmMsg::OptionsClose(id)),
        )
        .width(620.)
        .child(p.note(format!(
            "Kept for {} — used by Upload / Download, drag and drop, F5 and Synchronize",
            s.host.alias
        )))
        .child(bold("Mode"))
        .children(modes)
        .child(
            p.note(
                "Text needs SFTP or this computer; scp and rsync always copy bytes as they are.",
            )
            .text_size(px(12.)),
        )
        .child(
            Checkbox::new("newer")
                .label("New and updated files only")
                .tooltip(
                    "An existing file is replaced only when the copied one is newer; no question",
                )
                .checked(f.newer_only)
                .on_click(p.edit(move |d, yes: &bool| {
                    on(d, id, |d| d.opts_form.newer_only = *yes);
                })),
        )
        .child(
            Checkbox::new("verify")
                .label("Verify after the copy")
                .tooltip(if sftp {
                    "Compares the SHA-256 of both sides; the host's with sha256sum, or read back \
                     over SFTP. A difference is an error, and Retry copies that file again."
                } else {
                    need
                })
                .checked(f.verify)
                .disabled(!sftp)
                .on_click(p.edit(move |d, yes: &bool| {
                    on(d, id, |d| d.opts_form.verify = *yes);
                })),
        )
        .child(
            wrap()
                .child("Small files at once")
                .child(
                    div().w(px(60.)).child(
                        p.field("parallel", &f.parallel.to_string(), move |d, t| {
                            on(d, id, |d| {
                                let n = t.trim().parse().unwrap_or(d.opts_form.parallel);
                                d.opts_form.parallel = n.clamp(1, MAX_PARALLEL);
                            });
                        })
                        .lazy()
                        .read_only(!sftp),
                    ),
                )
                .child(
                    p.note(if sftp {
                        "Files under 1 MiB go over this many SFTP connections, each its own SSH \
                         login"
                    } else {
                        need
                    })
                    .text_size(px(12.)),
                ),
        )
        .child(bold("Exclude folders"))
        .child(
            p.field("exclude", &d.opts_exclude, move |d, t| {
                on(d, id, |d| d.opts_exclude = t);
            })
            .placeholder("node_modules; .git; dist  (* and ? allowed)"),
        )
        .child(
            wrap()
                .child(
                    p.act("save", Act::Edit, icons::SAVE, "Save")
                        .on_click(p.send(fm(FmMsg::OptionsSave(id)))),
                )
                .child(
                    p.button("cancel", icons::X, "Cancel")
                        .on_click(p.send(fm(FmMsg::OptionsClose(id)))),
                ),
        ),
    )
}

/// Edit favorites (#249): names, order, remove; nothing changes before Save.
fn favorites(p: &P<'_>, s: &FileSession, d: &FileDraft) -> Option<Dialog> {
    let id = s.id;
    let (side, rows) = d.fav_form.as_ref()?;
    let last = rows.len().saturating_sub(1);
    let list = rows.iter().enumerate().map(|(i, x)| {
        let change = |f: fn(&mut Vec<telepad_core::files::places::Favorite>, usize)| {
            p.edit(move |d: &mut Drafts, _: &ClickEvent| {
                on(d, id, |d| {
                    if let Some((_, v)) = &mut d.fav_form {
                        f(v, i);
                    }
                });
            })
        };
        div()
            .flex()
            .items_center()
            .gap_1()
            .py_0p5()
            .child(
                div()
                    .w(px(180.))
                    .child(p.field(("fav", i), &x.name, move |d, t| {
                        on(d, id, |d| {
                            if let Some((_, v)) = &mut d.fav_form
                                && let Some(x) = v.get_mut(i)
                            {
                                x.name = t;
                            }
                        });
                    })),
            )
            .when(i > 0, |r| {
                r.child(
                    tool(("fav-up", i), icons::CARET_UP, "Move up")
                        .on_click(change(|v, i| v.swap(i, i - 1))),
                )
            })
            .when(i < last, |r| {
                r.child(
                    tool(("fav-down", i), icons::CARET_DOWN, "Move down")
                        .on_click(change(|v, i| v.swap(i, i + 1))),
                )
            })
            .child(
                tool(("fav-x", i), icons::TRASH, "Remove from favorites").on_click(change(
                    |v, i| {
                        v.remove(i);
                    },
                )),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(p.mono(x.path.clone()).truncate().text_color(p.weak())),
            )
            .into_any_element()
    });
    let list = scroll("favorites", 360., list);
    let close = move |d: &mut Drafts| on(d, id, |d| d.fav_form = None);
    Some(
        Dialog::with(
            p,
            "files-favorites",
            icons::STAR,
            format!("Favorites on {}", where_text(s, *side)),
            close,
        )
        .width(580.)
        .child(list)
        .when(rows.is_empty(), |d| d.child(p.note("No favorites left")))
        .child(
            wrap()
                .child(
                    p.act("save", Act::Edit, icons::SAVE, "Save")
                        .on_click(p.send(fm(FmMsg::SaveFavorites(id)))),
                )
                .child(
                    p.button("cancel", icons::X, "Cancel")
                        .on_click(p.edit(move |d, _: &ClickEvent| close(d))),
                ),
        ),
    )
}
