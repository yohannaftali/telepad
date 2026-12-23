//! Dialogs about hosts: add / edit with Remote Desktop settings (#102,
//! #108), import from a file or pasted text, and how a container runs.

use gpui_kit::component::Disableable;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::radio::Radio;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_app::{Drafts, Editor, Msg, RunInfoView};
use telepad_core::config::{Access, SetKind};
use telepad_core::rdp::{Audio, AuthLevel, GatewayUse, RdpSettings, Screen};
use telepad_core::store::ImportMode;

use crate::icons;
use crate::menu::Item;
use crate::theme::pal;
use crate::turn::Spinner;
use crate::ui::{Act, Dialog, Field, Fold, P, copies, wrap};

/// Every dialog of this file that is asked for now.
pub fn dialogs(p: &P<'_>) -> [Option<Dialog>; 4] {
    [editor(p), import(p), paste(p), run_info(p)]
}

/// Changes the editor's draft, when it is open.
fn on_ed(d: &mut Drafts, f: impl FnOnce(&mut Editor)) {
    if let Some(e) = &mut d.editor {
        f(e);
    }
}

fn row(name: &'static str, e: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(div().w(px(130.)).flex_none().child(name))
        .child(div().flex_1().min_w_0().child(e))
}

/// A field of a given width.
fn sized(w: f32, f: Field) -> Div {
    div().w(px(w)).child(f)
}

impl P<'_> {
    fn ed_field(&self, id: &'static str, value: &str, set: fn(&mut Editor, String)) -> Field {
        self.field(id, value, move |d, text| on_ed(d, |e| set(e, text)))
    }

    fn ed_check(
        &self,
        id: &'static str,
        text: &'static str,
        on: bool,
        set: fn(&mut Editor, bool),
    ) -> Checkbox {
        Checkbox::new(id)
            .label(text)
            .checked(on)
            .on_click(self.edit(move |d, on: &bool| on_ed(d, |e| set(e, *on))))
    }

    fn ed_radio(&self, text: &'static str, on: bool, set: fn(&mut Editor)) -> Radio {
        Radio::new(text)
            .label(text)
            .checked(on)
            .on_click(self.edit(move |d, _: &bool| on_ed(d, set)))
    }

    /// Choices of the Remote Desktop settings.
    fn rdp_choice<T: Copy + PartialEq + 'static>(
        &self,
        id: &'static str,
        now: T,
        options: &[(T, &'static str)],
        set: fn(&mut RdpSettings, T),
    ) -> impl IntoElement + use<T> {
        let shown = options.iter().find(|o| o.0 == now).map_or("", |o| o.1);
        let items = options
            .iter()
            .map(|&(v, text)| {
                Item::edit(self, text, v == now, move |d| {
                    on_ed(d, |e| set(&mut e.rdp, v));
                })
            })
            .collect();
        self.choice(id, shown, items)
    }
}

fn editor(p: &P<'_>) -> Option<Dialog> {
    let ed = p.d.editor.as_ref()?;
    let e = &ed.entry;
    let rdp = ed.access == Access::Rdp;
    let mut d = Dialog::new(p, "host-editor", icons::EDIT, ed.title(), Msg::EditorClose)
        .width(640.)
        .children(ed.cloned_from.as_ref().map(|src| {
            p.note(format!(
                "User, Port and IdentityFile copied from {src}; enter the new alias and HostName."
            ))
        }))
        .child(row(
            "Access",
            wrap()
                .child(p.ed_radio("SSH (monitored)", !rdp, |e| e.set_access(Access::Ssh)))
                .child(p.ed_radio("RDP only (Windows)", rdp, |e| e.set_access(Access::Rdp))),
        ))
        .when(rdp, |d| {
            d.child(p.note(
                "No SSH: the app only checks that the RDP port answers. User and IdentityFile \
                 are not used.",
            ))
        })
        .child(row(
            "Alias (Host)",
            p.ed_field("ed-alias", &e.alias, |e, t| e.entry.alias = t)
                .placeholder("e.g. web01")
                .focused(),
        ))
        .child(row(
            "Description",
            p.ed_field("ed-note", &e.note, |e, t| e.entry.note = t)
                .placeholder("shown under the host name"),
        ));
    // Optional group and cluster (#144, #145); new ones are added on the
    // Groups / Clusters pages.
    for kind in SetKind::ALL {
        let now = e.set(kind);
        let names = telepad_app::sets::list(p.m, kind)
            .iter()
            .map(|s| s.name.clone());
        let items = std::iter::once(String::new())
            .chain(names)
            .map(|name| {
                let text = telepad_app::sets::shown_name(kind, &name).to_string();
                Item::edit(p, &text, name == now, move |d| {
                    on_ed(d, |e| *e.entry.set_mut(kind) = name.clone());
                })
            })
            .collect();
        let shown = telepad_app::sets::shown_name(kind, now);
        d = d.child(row(
            kind.title(),
            wrap().child(p.choice(kind.title(), shown, items)),
        ));
    }
    let keys: Vec<Item> = std::iter::once(Item::Label("Keys in ~/.ssh".into()))
        .chain(ed.key_choices.iter().map(|k| {
            let key = k.clone();
            Item::edit(p, k, *k == ed.identity, move |d| {
                on_ed(d, |e| e.identity = key.clone());
            })
        }))
        .collect();
    d = d
        .child(row(
            "HostName / IP",
            p.ed_field("ed-host", &e.hostname, |e, t| e.entry.hostname = t)
                .placeholder("192.0.2.58"),
        ))
        .child(row(
            "User",
            p.ed_field("ed-user", &e.user, |e, t| e.entry.user = t),
        ))
        .child(row(
            "Port",
            sized(90., p.ed_field("ed-port", &ed.port, |e, t| e.port = t)),
        ))
        .child(row(
            "IdentityFile",
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    div().flex_1().child(
                        p.ed_field("ed-key", &ed.identity, |e, t| e.identity = t)
                            .placeholder("~/.ssh/id_ed25519"),
                    ),
                )
                .when(!ed.key_choices.is_empty(), |d| {
                    d.child(
                        p.choice("ed-keys", "Keys", keys)
                            .tooltip("Choose a key found in ~/.ssh"),
                    )
                })
                .child(
                    p.button("ed-browse", icons::FOLDER_OPEN, "Browse…")
                        .tooltip(
                            "Opens in ~/.ssh. On macOS press Cmd+Shift+. in the dialog to show \
                             hidden folders; you can also type a path such as ~/.ssh/id_ed25519.",
                        )
                        .on_click(p.send(Msg::EditorBrowseKey)),
                ),
        ))
        .child(row(
            "Monitored",
            p.ed_check("ed-monitored", "poll this host", ed.monitored, |e, on| {
                e.monitored = on;
            }),
        ))
        .child(row(
            "Other ssh options",
            p.ed_field("ed-options", &ed.options, |e, t| e.options = t)
                .placeholder("One 'Keyword value' per line, e.g. ProxyJump bastion")
                .rows(3),
        ))
        .child(rdp_settings(p, ed))
        .children(ed.error.as_ref().map(|e| p.danger(e.clone())));
    let mut foot = wrap()
        .pt_1()
        .child(
            p.act("ed-save", Act::Add, icons::SAVE, "Save")
                .on_click(p.send(Msg::EditorSave)),
        )
        .child(
            p.button("ed-cancel", icons::X, "Cancel")
                .on_click(p.send(Msg::EditorClose)),
        );
    if e.id.is_some() {
        foot = foot.child(div().flex_1());
        foot = if ed.confirm_delete {
            foot.child(
                p.button("ed-keep", icons::UNDO, "Keep")
                    .on_click(p.edit(|d, _: &ClickEvent| on_ed(d, |e| e.confirm_delete = false))),
            )
            .child(
                p.act("ed-really", Act::Danger, icons::TRASH, "Really delete")
                    .on_click(p.send(Msg::EditorDelete)),
            )
        } else {
            foot.child(
                p.act("ed-delete", Act::Danger, icons::TRASH, "Delete")
                    .on_click(p.edit(|d, _: &ClickEvent| on_ed(d, |e| e.confirm_delete = true))),
            )
        };
    }
    Some(d.child(foot))
}

/// Saved Remote Desktop settings (#102): open for RDP-only hosts, optional
/// for SSH hosts.
fn rdp_settings(p: &P<'_>, ed: &Editor) -> Fold {
    let open = ed.access == Access::Rdp || ed.rdp_on;
    let fold = Fold::new("ed-rdp", open, |_| {
        icons::label(icons::MONITOR, "Remote Desktop settings").into_any_element()
    })
    .child(p.ed_check(
        "rdp-on",
        "Save Remote Desktop settings for this host (used by Open RDP)",
        ed.rdp_on,
        |e, on| e.rdp_on = on,
    ))
    .child(
        wrap()
            .child(
                p.button("rdp-import", icons::IMPORT, "Import .rdp…")
                    .tooltip(
                        "Fill these settings from a .rdp file saved by Remote Desktop Connection \
                         (a saved password in it is ignored)",
                    )
                    .on_click(p.send(Msg::EditorRdpImport)),
            )
            .child(
                p.button("rdp-export", icons::EXPORT, "Export .rdp…")
                    .tooltip("Save these settings as a .rdp file")
                    .disabled(!ed.rdp_on)
                    .on_click(p.send(Msg::EditorRdpExport)),
            ),
    );
    if !ed.rdp_on {
        return fold.child(
            p.note("Off: Open RDP connects to HostName:Port with the client's defaults.")
                .text_size(px(12.)),
        );
    }
    let r = &ed.rdp;
    let window = matches!(r.screen, Screen::Window { .. });
    let mut fold = fold
        .child(row(
            "Address",
            wrap()
                .child(sized(
                    210.,
                    p.ed_field("rdp-address", &r.address, |e, t| e.rdp.address = t)
                        .placeholder("empty: HostName"),
                ))
                .child("Port")
                .child(sized(
                    80.,
                    p.ed_field("rdp-port", &ed.rdp_port, |e, t| e.rdp_port = t)
                        .placeholder("3389"),
                )),
        ))
        .child(row(
            "User / domain",
            wrap()
                .child(sized(
                    170.,
                    p.ed_field("rdp-user", &r.user, |e, t| e.rdp.user = t)
                        .placeholder("user"),
                ))
                .child(sized(
                    140.,
                    p.ed_field("rdp-domain", &r.domain, |e, t| e.rdp.domain = t)
                        .placeholder("domain"),
                )),
        ))
        .child(row(
            "Display",
            wrap()
                .child(
                    p.ed_radio("Full screen", r.screen == Screen::FullScreen, |e| {
                        e.rdp.screen = Screen::FullScreen;
                    }),
                )
                .child(p.ed_radio("Window", window, |e| {
                    if !matches!(e.rdp.screen, Screen::Window { .. }) {
                        e.rdp.screen = Screen::Window {
                            width: 1600,
                            height: 900,
                        };
                    }
                }))
                .child(p.ed_radio("Fit the window", r.screen == Screen::Fit, |e| {
                    e.rdp.screen = Screen::Fit;
                })),
        ));
    if window {
        fold = fold.child(row(
            "Size",
            wrap()
                .child(sized(
                    80.,
                    p.ed_field("rdp-width", &ed.rdp_width, |e, t| e.rdp_width = t),
                ))
                .child("×")
                .child(sized(
                    80.,
                    p.ed_field("rdp-height", &ed.rdp_height, |e, t| e.rdp_height = t),
                )),
        ));
    }
    fold = fold
        .child(row(
            "",
            wrap()
                .child(
                    p.ed_check("rdp-multimon", "All monitors", r.multimon, |e, on| {
                        e.rdp.multimon = on;
                    }),
                )
                .when(r.screen != Screen::Fit, |d| {
                    d.child(
                        p.ed_check("rdp-scale", "Scale to the window", r.scale, |e, on| {
                            e.rdp.scale = on;
                        })
                        .tooltip(
                            "smart sizing: the remote desktop keeps its size and is shrunk or \
                             stretched to the window",
                        ),
                    )
                })
                .child(p.rdp_choice(
                    "rdp-bpp",
                    r.color_depth,
                    &[
                        (32u8, "32 bit colour"),
                        (24, "24 bit colour"),
                        (16, "16 bit colour"),
                        (15, "15 bit colour"),
                    ],
                    |r, v| r.color_depth = v,
                )),
        ))
        .child(row(
            "Bring along",
            wrap()
                .child(p.ed_check("rdp-clip", "Clipboard", r.clipboard, |e, on| {
                    e.rdp.clipboard = on;
                }))
                .child(p.ed_check("rdp-print", "Printers", r.printers, |e, on| {
                    e.rdp.printers = on;
                }))
                .child("Drives")
                .child(sized(
                    130.,
                    p.ed_field("rdp-drives", &r.drives, |e, t| e.rdp.drives = t)
                        .placeholder("none, * or C:;D:"),
                )),
        ))
        .child(row(
            "Sound",
            wrap()
                .child(p.ed_radio("Here", r.audio == Audio::Local, |e| {
                    e.rdp.audio = Audio::Local;
                }))
                .child(
                    p.ed_radio("On the remote computer", r.audio == Audio::Remote, |e| {
                        e.rdp.audio = Audio::Remote
                    }),
                )
                .child(p.ed_radio("Off", r.audio == Audio::Off, |e| {
                    e.rdp.audio = Audio::Off;
                })),
        ))
        .child(row(
            "Session",
            wrap()
                .child(
                    p.ed_check("rdp-admin", "Admin session (/admin)", r.admin, |e, on| {
                        e.rdp.admin = on;
                    }),
                )
                .child(
                    p.ed_check("rdp-detect", "Detect the network", r.autodetect, |e, on| {
                        e.rdp.autodetect = on
                    }),
                ),
        ))
        .child(row(
            "RD Gateway",
            wrap()
                .child(sized(
                    190.,
                    p.ed_field("rdp-gateway", &r.gateway, |e, t| e.rdp.gateway = t)
                        .placeholder("gateway host"),
                ))
                .child(p.rdp_choice(
                    "rdp-gateway-use",
                    r.gateway_use,
                    &[
                        (GatewayUse::Never, "not used"),
                        (GatewayUse::Always, "always"),
                        (GatewayUse::Detect, "when needed"),
                    ],
                    |r, v| r.gateway_use = v,
                )),
        ))
        .child(row(
            "Server check",
            wrap().child(p.rdp_choice(
                "rdp-auth",
                r.auth_level,
                &[
                    (AuthLevel::Warn, "warn me"),
                    (AuthLevel::Refuse, "do not connect"),
                    (AuthLevel::Connect, "connect anyway"),
                ],
                |r, v| r.auth_level = v,
            )),
        ));
    if !r.extra.is_empty() {
        let text = format!("{} more line(s) from the imported file", r.extra.len());
        fold = fold.child(
            Fold::new("rdp-extra", false, move |_| text.clone().into_any_element())
                .children(r.extra.iter().map(|l| p.mono(l.clone()).text_size(px(12.))))
                .child(
                    p.link("rdp-drop", "Drop them")
                        .on_click(p.edit(|d, _: &ClickEvent| on_ed(d, |e| e.rdp.extra.clear()))),
                ),
        );
    }
    fold.children(rdp_password(p, ed))
}

/// Windows Credential Manager (#108): the password goes to Windows, never
/// into Telepad's files.
fn rdp_password(p: &P<'_>, ed: &Editor) -> Vec<Div> {
    if !telepad_core::platform::RDP_CREDENTIALS {
        return vec![
            p.note(
                "No password is stored: Remote Desktop asks for it and keeps it in its own \
                 keychain.",
            )
            .text_size(px(12.)),
        ];
    }
    let state = match ed.rdp_cred_saved {
        _ if ed.rdp_cred_busy => "saving…".to_string(),
        None => "checking…".to_string(),
        Some(true) => format!(
            "saved in Windows Credential Manager for {}",
            ed.rdp_address()
        ),
        Some(false) => "not saved: Remote Desktop asks for it".to_string(),
    };
    let mut v = vec![
        row("Password", p.note(state)),
        wrap()
            .child(sized(
                160.,
                p.ed_field("rdp-pass", ed.rdp_cred_pass.expose(), |e, t| {
                    e.rdp_cred_pass.set(t);
                })
                .placeholder("password")
                .masked(),
            ))
            .child(sized(
                160.,
                p.ed_field("rdp-pass2", ed.rdp_cred_pass2.expose(), |e, t| {
                    e.rdp_cred_pass2.set(t);
                })
                .placeholder("repeat")
                .masked(),
            ))
            .child(
                p.act(
                    "rdp-cred",
                    Act::Add,
                    icons::LOCK,
                    "Save in Credential Manager",
                )
                .tooltip(format!(
                    "Windows keeps it as TERMSRV/{} for {}; Telepad never stores it",
                    ed.rdp_address(),
                    ed.rdp_login()
                ))
                .disabled(ed.rdp_cred_busy)
                .on_click(p.send(Msg::EditorRdpCredSave)),
            )
            .when(ed.rdp_cred_saved == Some(true), |d| {
                d.child(
                    p.act("rdp-forget", Act::Danger, icons::TRASH, "Forget")
                        .disabled(ed.rdp_cred_busy)
                        .on_click(p.send(Msg::EditorRdpCredForget)),
                )
            }),
    ];
    match &ed.rdp_cred_note {
        Some(Ok(t)) => v.push(p.color(pal(p.cx).success, t.clone())),
        Some(Err(e)) => v.push(p.danger(e.clone())),
        None => {}
    }
    v
}

/// The import preview: Merge or Replace.
fn import(p: &P<'_>) -> Option<Dialog> {
    let i = p.m.import.as_ref()?;
    let mode = |m: ImportMode, text: &'static str| {
        let core = p.core.clone();
        Radio::new(text)
            .label(text)
            .checked(i.mode == m)
            .on_click(move |_, _, cx| core.update(cx, |c, cx| c.send(Msg::ImportMode(m), cx)))
    };
    let mut d = Dialog::new(
        p,
        "import-hosts",
        icons::IMPORT,
        "Import hosts",
        Msg::ImportCancel,
    )
    .width(560.)
    .child(p.mono(i.path.display().to_string()))
    .child(format!("{} hosts", i.inventory.hosts.len()));
    if !i.skipped.is_empty() {
        d = d
            .child(p.warning(format!("{} line(s) / host(s) left out:", i.skipped.len())))
            .children(
                i.skipped
                    .iter()
                    .map(|s| p.mono(s.clone()).text_size(px(12.))),
            );
    }
    if !i.inventory.global.is_empty() {
        d = d.child(p.note("Includes global options (Host * / Match)"));
    }
    d = d
        .child(mode(
            ImportMode::Merge,
            "Merge — add new, update same alias, keep others",
        ))
        .child(mode(
            ImportMode::Replace,
            "Replace — hosts become exactly this list",
        ));
    d = match &i.preview {
        Ok(v) => d
            .child(format!(
                "{} added · {} updated · {} unchanged",
                v.added, v.updated, v.unchanged
            ))
            .when(!v.removed.is_empty(), |d| {
                d.child(p.danger(removed_text(&v.removed)))
            }),
        Err(e) => d.child(p.danger(e.clone())),
    };
    Some(
        d.child(
            wrap()
                .pt_1()
                .child(
                    p.act("import", Act::Add, icons::IMPORT, "Import")
                        .disabled(i.preview.is_err())
                        .on_click(p.send(Msg::ImportApply)),
                )
                .child(
                    p.button("cancel", icons::X, "Cancel")
                        .on_click(p.send(Msg::ImportCancel)),
                ),
        ),
    )
}

/// "Import from pasted text…": Next goes to the import preview.
fn paste(p: &P<'_>) -> Option<Dialog> {
    let t = p.d.paste.as_ref()?;
    Some(
        Dialog::new(
            p,
            "import-paste",
            icons::IMPORT,
            "Import from pasted text",
            Msg::PasteCancel,
        )
        .width(580.)
        .child(
            "Paste OpenSSH config text (Host blocks), or one host per line: \
             [alias] [user@]host[:port]",
        )
        .children(
            [
                "web01 admin@192.0.2.10",
                "nas01 192.0.2.20:2222",
                "198.51.100.7",
            ]
            .map(|l| p.mono(l).text_color(p.weak())),
        )
        .child(
            p.field("paste", &t.text, |d, text| {
                if let Some(t) = &mut d.paste {
                    t.text = text;
                }
            })
            .placeholder("Paste here (Ctrl+V)")
            .rows(10),
        )
        .children(t.problems.iter().map(|e| p.danger(e.clone())))
        .child(
            wrap()
                .pt_1()
                .child(
                    p.act("paste-next", Act::Add, icons::IMPORT, "Next: preview")
                        .disabled(t.text.trim().is_empty())
                        .on_click(p.send(Msg::PasteApply)),
                )
                .child(
                    p.button("paste-clip", icons::COPY, "Paste from clipboard")
                        .on_click(p.send(Msg::PasteFromClipboard)),
                )
                .child(
                    p.button("cancel", icons::X, "Cancel")
                        .on_click(p.send(Msg::PasteCancel)),
                ),
        ),
    )
}

/// How a container runs: `docker run` and its compose files, read-only.
fn run_info(p: &P<'_>) -> Option<Dialog> {
    let view = p.d.run_info.as_ref()?;
    let title = match view {
        RunInfoView::Loading { container, .. } => format!("How {container} runs"),
        RunInfoView::Ready(i) => format!("How {} runs", i.container),
    };
    let d = Dialog::new(p, "run-info", icons::CONTAINER, title, Msg::CloseRunInfo).width(800.);
    let info = match view {
        RunInfoView::Loading { host, .. } => {
            return Some(
                d.child(
                    wrap()
                        .child(Spinner::new())
                        .child(format!("Reading docker inspect on {host}…")),
                ),
            );
        }
        RunInfoView::Ready(i) => i,
    };
    if let Some(e) = &info.error {
        return Some(d.child(p.danger(e.clone())));
    }
    let code = |n: usize, name: &str, text: &str| {
        let lines = text.lines().count().clamp(2, 18);
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                wrap()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name.to_string()),
                    )
                    .child(
                        p.button(("copy", n), icons::COPY, "Copy")
                            .on_click(copies(text.to_string())),
                    ),
            )
            // Selectable; what is typed in it goes nowhere.
            .child(p.field(("code", n), text, |_, _| {}).rows(lines))
    };
    Some(
        d.child(p.note(
            "Rebuilt from docker inspect: image defaults (environment, command) show up as \
             options. Values that look like secrets are replaced by ***.",
        ))
        .child(code(0, "docker run", &info.docker_run))
        .children(
            info.compose_files
                .iter()
                .enumerate()
                .map(|(n, (path, text))| code(n + 1, path, text)),
        ),
    )
}

/// What a Replace deletes: how many hosts, and their names.
fn removed_text(names: &[String]) -> String {
    format!(
        "{} host(s) not in the file will be deleted: {}",
        names.len(),
        name_list(names)
    )
}

/// The first names of a list, and how many more there are.
pub fn name_list(names: &[String]) -> String {
    const SHOWN: usize = 10;
    // A name that is no alias can hold anything, line breaks too.
    let one = |n: &String| {
        let mut c = n.chars().map(|c| if c.is_control() { ' ' } else { c });
        let short: String = c.by_ref().take(40).collect();
        match c.next() {
            Some(_) => format!("{short}…"),
            None => short,
        }
    };
    let mut list: Vec<String> = names.iter().take(SHOWN).map(one).collect();
    if names.len() > SHOWN {
        list.push(format!("{} more", names.len() - SHOWN));
    }
    list.join(", ")
}

#[cfg(test)]
mod tests {
    use super::removed_text;

    #[test]
    fn the_hosts_a_replace_deletes_are_named() {
        let t = removed_text(&["web-01".into(), "bad\nname".into()]);
        assert!(t.ends_with("deleted: web-01, bad name"), "{t}");
        let many: Vec<String> = (0..12).map(|i| format!("h{i}")).collect();
        assert!(removed_text(&many).ends_with("h9, 2 more"));
        assert!(removed_text(&["x".repeat(99)]).ends_with("x…"));
    }
}
