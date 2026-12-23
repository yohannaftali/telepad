//! Dialogs over the workspace: delete a host, add / delete / leave a
//! workspace, software update. Each is drawn while the model asks for it.

use gpui_kit::component::Disableable;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_app::workspace::WkMsg;
use telepad_app::{Msg, UpdatePhase};
use telepad_core::prefs::{MAX_LABEL, NONE_LABEL, OWN_LABEL};
use telepad_core::update::{self, CURRENT_VERSION, DEFAULT_REPO};

use crate::icons::{self, label};
use crate::theme::pal;
use crate::turn::Spinner;
use crate::ui::{Act, Dialog, P};

fn wk(m: WkMsg) -> Msg {
    Msg::Wk(m)
}

fn buttons() -> Div {
    div().flex().flex_wrap().gap_2().pt_1()
}

/// Every dialog that is asked for now.
pub fn all(p: &P<'_>) -> Vec<AnyElement> {
    [
        delete_host(p),
        update_window(p),
        add_workspace(p),
        delete_workspace(p),
        export_pdf(p),
    ]
    .into_iter()
    .chain(crate::host_editor::dialogs(p))
    .chain([crate::host::dialogs(p)])
    .chain(crate::sets::dialogs(p))
    .chain(crate::mykeys::dialogs(p))
    .chain(crate::host_sync::dialogs(p))
    .chain(crate::portainer::dialogs(p).into_iter().map(Some))
    .chain(crate::files_dialogs::dialogs(p).into_iter().map(Some))
    .chain(crate::database_dialogs::dialogs(p).into_iter().map(Some))
    .chain(crate::text_editor::dialogs(p).into_iter().map(Some))
    // Closing Telepad is asked over whatever else is open.
    .chain([leave(p)])
    .flatten()
    .map(IntoElement::into_any_element)
    .collect()
}

fn delete_host(p: &P<'_>) -> Option<Dialog> {
    let (_, alias) = p.m.pending_delete.as_ref()?;
    Some(
        Dialog::new(
            p,
            "delete-host",
            icons::TRASH,
            "Delete host",
            Msg::CancelDelete,
        )
        .child(format!("Delete {alias} from the host database?"))
        .child(p.note("Its ssh config entry is removed too. Export first if you may need it back."))
        .child(
            buttons()
                .child(
                    p.act("delete", Act::Danger, icons::TRASH, "Delete")
                        .on_click(p.send(Msg::ConfirmDelete)),
                )
                .child(
                    p.button("cancel", icons::X, "Cancel")
                        .on_click(p.send(Msg::CancelDelete)),
                ),
        ),
    )
}

/// A PDF of many rows asks first (#153).
fn export_pdf(p: &P<'_>) -> Option<Dialog> {
    use telepad_app::grid::TableMsg;
    let (data, _) = p.m.table_ask.as_ref()?;
    let no = Msg::Table(TableMsg::Answer(false));
    Some(
        Dialog::new(
            p,
            "export-pdf",
            icons::FILE_PDF,
            "Export as PDF",
            no.clone(),
        )
        .child(format!(
            "Export {} rows of {} as PDF?",
            data.rows.len(),
            data.title
        ))
        .child(p.note(
            "A PDF this long takes a while and runs to many pages; CSV or Excel may suit \
                 better.",
        ))
        .child(
            buttons()
                .child(
                    p.button("export", icons::FILE_PDF, "Export")
                        .on_click(p.send(Msg::Table(TableMsg::Answer(true)))),
                )
                .child(p.button("cancel", icons::X, "Cancel").on_click(p.send(no))),
        ),
    )
}

fn add_workspace(p: &P<'_>) -> Option<Dialog> {
    let add = p.d.ws_add.as_ref()?;
    let core = p.core.clone();
    let name = p
        .field("ws-name", &add.label, |d, text| {
            if let Some(a) = &mut d.ws_add {
                a.label = text;
                a.error = None;
            }
        })
        .placeholder("Name, e.g. Backups")
        .focused()
        .on_enter(move |cx| {
            core.update(cx, |c, cx| {
                let name = c.state.drafts.ws_add.as_ref().map(|a| a.label.clone());
                if let Some(name) = name {
                    c.send(wk(WkMsg::Add(name)), cx);
                }
            });
        });
    Some(
        Dialog::new(
            p,
            "add-workspace",
            icons::LAYOUT,
            "Add workspace",
            wk(WkMsg::CancelAdd),
        )
        .width(360.)
        .child("A new workspace with the windows that are open now.")
        .child(name)
        .children(add.error.as_ref().map(|e| p.danger(e.clone())))
        .child(
            buttons()
                .child(
                    p.act("add", Act::Add, icons::PLUS, "Add")
                        .on_click(p.send(wk(WkMsg::Add(add.label.clone())))),
                )
                .child(
                    p.button("cancel", icons::X, "Cancel")
                        .on_click(p.send(wk(WkMsg::CancelAdd))),
                ),
        )
        .child(
            p.note(format!(
                "1–{MAX_LABEL} characters; not {NONE_LABEL} or {OWN_LABEL}"
            ))
            .text_size(px(12.)),
        ),
    )
}

fn delete_workspace(p: &P<'_>) -> Option<Dialog> {
    let name = p.d.ws_delete.clone()?;
    Some(
        Dialog::new(
            p,
            "delete-workspace",
            icons::TRASH,
            "Delete workspace",
            wk(WkMsg::CancelDelete),
        )
        .child(format!("Delete the workspace {name}?"))
        .child(p.note("Only the saved set of windows goes; hosts and files are not touched."))
        .child(
            buttons()
                .child(
                    p.act("delete", Act::Danger, icons::TRASH, "Delete")
                        .on_click(p.send(wk(WkMsg::Delete(name)))),
                )
                .child(
                    p.button("cancel", icons::X, "Cancel")
                        .on_click(p.send(wk(WkMsg::CancelDelete))),
                ),
        ),
    )
}

/// What leaving a workspace or Telepad would lose (#99).
fn leave(p: &P<'_>) -> Option<Dialog> {
    let ask = p.d.ws_leave.as_ref()?;
    let (title, why) = match &ask.to {
        Some(c) => (
            "Leave this workspace?",
            format!(
                "Going to {} resets these windows; what is listed below is lost:",
                c.label()
            ),
        ),
        None => (
            "Close Telepad?",
            "Closing Telepad loses what is listed below:".to_string(),
        ),
    };
    let mut lines = Vec::new();
    let mut last = "";
    for (win, what) in &ask.items {
        if win != last {
            lines.push(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(win.to_string()),
            );
            last = win;
        }
        lines.push(label(icons::WARNING, what.clone()).pl_4());
    }
    Some(
        Dialog::new(p, "leave", icons::WARNING, title, wk(WkMsg::LeaveBack))
            .width(480.)
            .child(why)
            .child(
                div()
                    .id("losses")
                    .max_h(px(260.))
                    .overflow_y_scroll()
                    .children(lines),
            )
            .when(ask.background > 0, |d| {
                d.child(label(
                    icons::INFO,
                    format!(
                        "{} file transfer(s) keep running in the background.",
                        ask.background
                    ),
                ))
            })
            .child(p.note("To keep them, choose Back, then save or apply them first."))
            .child(
                buttons()
                    .child(
                        p.act("yes", Act::Danger, icons::CHECK, "Yes")
                            .on_click(p.send(wk(WkMsg::LeaveYes))),
                    )
                    .child(
                        p.button("back", icons::ARROW_LEFT, "Back")
                            .on_click(p.send(wk(WkMsg::LeaveBack))),
                    ),
            ),
    )
}

fn update_window(p: &P<'_>) -> Option<Dialog> {
    let u = &p.m.update;
    if !u.window {
        return None;
    }
    let warning = |s: String| div().text_color(pal(p.cx).warning).child(s);
    let busy = |s: &'static str| {
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(Spinner::new())
            .child(s)
    };
    let mut d = Dialog::new(
        p,
        "update-window",
        icons::IMPORT,
        "Software update",
        Msg::UpdateWindow(false),
    )
    .child(format!("Installed: {CURRENT_VERSION}"));
    d = match &u.check {
        Some(c) => {
            let repo = u.config.as_ref().map_or("", |x| x.repo.as_str());
            d.child(format!("Latest release of {repo}: {}", c.version))
                .children(c.notes.as_ref().map(|n| {
                    div()
                        .id("notes")
                        .max_h(px(160.))
                        .overflow_y_scroll()
                        .child(p.note(n.clone()))
                }))
                .when(!c.page_url.is_empty(), |d| {
                    d.child(
                        p.link("release-page", "Release page on GitHub")
                            .on_click(p.send(Msg::OpenUrl(c.page_url.clone()))),
                    )
                })
                .when(c.newer && c.asset.is_none(), |d| {
                    d.child(warning(format!(
                        "This release has no {} download.",
                        update::asset_name(&c.version)
                    )))
                })
        }
        None => d.child(p.note("Not checked yet")),
    };
    d = d.children(u.error.as_ref().map(|e| p.danger(e.clone())));
    d = d.child(match &u.phase {
        UpdatePhase::Checking => busy("Checking…"),
        UpdatePhase::Installing => busy("Downloading and installing…"),
        UpdatePhase::Installed(v) => buttons()
            .items_center()
            .child(format!("{v} is installed."))
            .child(
                p.act("restart", Act::Add, icons::REFRESH, "Restart now")
                    .on_click(p.send(Msg::Restart)),
            ),
        UpdatePhase::Idle => buttons()
            .when(u.can_install(), |b| {
                b.child(
                    p.act("install", Act::Add, icons::IMPORT, "Update now")
                        .on_click(p.send(Msg::UpdateInstall)),
                )
                .child(
                    p.button("later", icons::CLOCK, "Later")
                        .on_click(p.send(Msg::UpdateLater)),
                )
            })
            .child(
                p.button("check", icons::REFRESH, "Check now")
                    .disabled(u.config.is_none())
                    .on_click(p.send(Msg::UpdateCheck)),
            ),
    });
    let form = &p.d.update_form;
    let row = |name: &'static str, e: AnyElement| {
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().w(px(150.)).flex_none().child(name))
            .child(div().flex_1().child(e))
    };
    Some(
        d.child(
            div()
                .pt_2()
                .font_weight(FontWeight::SEMIBOLD)
                .child("Update source"),
        )
        .child(row(
            "Check for updates",
            Checkbox::new("enabled")
                .label("at start and every 6 h")
                .checked(form.enabled)
                .on_click(p.edit(|d, on: &bool| d.update_form.enabled = *on))
                .into_any_element(),
        ))
        .child(row(
            "Install automatically",
            Checkbox::new("auto")
                .label("download, verify and install new releases")
                .tooltip(
                    "The SHA-256 is checked before anything is replaced. The new version runs \
                     after the next restart (Restart button in the top bar).",
                )
                .checked(form.auto_install)
                .disabled(!form.enabled)
                .on_click(p.edit(|d, on: &bool| d.update_form.auto_install = *on))
                .into_any_element(),
        ))
        .child(row(
            "GitHub repository",
            p.field("repo", &form.repo, |d, text| d.update_form.repo = text)
                .placeholder(DEFAULT_REPO)
                .into_any_element(),
        ))
        .child(
            p.note(
                "Reads the latest GitHub release over HTTPS (no account needed) and checks the \
                 download against its .sha256 file.",
            )
            .text_size(px(12.)),
        )
        .children(p.d.update_form_error.as_ref().map(|e| p.danger(e.clone())))
        .child(
            buttons().child(
                p.button("save", icons::SAVE, "Save")
                    .on_click(p.send(Msg::UpdateSaveSettings)),
            ),
        ),
    )
}

/// The database is of a newer Telepad (#180): why, and the way out.
pub fn newer_database(p: &P<'_>, n: &telepad_core::store::NewerSchema) -> Div {
    let u = &p.m.update;
    let why = n.explanation();
    let busy = |s: &'static str| {
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(Spinner::new())
            .child(s)
    };
    let state = match &u.phase {
        UpdatePhase::Checking => Some(busy("Checking GitHub for the latest Telepad…")),
        UpdatePhase::Installing => Some(busy("Downloading, verifying SHA-256 and installing…")),
        UpdatePhase::Installed(v) => Some(p.color(
            pal(p.cx).success,
            format!("Telepad {v} is installed. Restart to open the database."),
        )),
        UpdatePhase::Idle => None,
    };
    let page = u.check.as_ref().map(|c| &c.page_url);
    let page = page.filter(|x| !x.is_empty()).map(|url| {
        p.link("release-page", "Release page on GitHub")
            .on_click(p.send(Msg::OpenUrl(url.clone())))
    });
    let go = match &u.phase {
        UpdatePhase::Installed(_) => p
            .act("restart", Act::Add, icons::REFRESH, "Restart now")
            .on_click(p.send(Msg::Restart)),
        phase => p
            .act("update", Act::Add, icons::IMPORT, "Update Telepad")
            .disabled(*phase != UpdatePhase::Idle)
            .on_click(p.send(Msg::FatalUpdate)),
    };
    let dir = n.path.parent().filter(|d| !d.as_os_str().is_empty());
    let folder = dir.map(|d| {
        p.button("folder", icons::FOLDER, "Open the database folder")
            .on_click(p.send(Msg::OpenFolder(d.to_path_buf())))
    });
    let copy = Msg::CopyText {
        text: why.clone(),
        notice: "Message copied to clipboard".into(),
    };
    div().flex_1().flex().justify_center().pt_8().child(
        div()
            .w(px(580.))
            .flex()
            .flex_col()
            .gap_3()
            .child(
                p.warning("Database from a newer Telepad")
                    .text_size(px(20.))
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(why)
            .children(state)
            .children(page)
            .children(u.error.as_ref().map(|e| p.danger(e.clone())))
            .child(
                buttons().child(go).children(folder).child(
                    p.button("copy", icons::COPY, "Copy the message")
                        .on_click(p.send(copy)),
                ),
            ),
    )
}
