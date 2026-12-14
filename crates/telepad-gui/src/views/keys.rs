//! Authorized keys page (#49, #78): what each host's `~/.ssh/authorized_keys`
//! holds — by server or by public key, with revoke / add shortcuts — and the
//! Add / revoke form (paste one key, pick hosts, type the confirmation word).

use eframe::egui::{self, RichText};
use telepad_app::{AkHost, Drafts, KeysDraft, KeysTab, Model, Msg, key_holders, key_selectable};
use telepad_core::authorized_keys::{AuthKey, KeyAction, PublicKey};
use telepad_core::config::Access;

use crate::icons::{self, label as il};
use crate::widgets::{Act, act_button, act_small, tab, tab_bar, usage_color};

/// The Authorized keys page (an inner window of the workspace).
pub fn keys_page(ui: &mut egui::Ui, m: &Model, d: &mut Drafts, out: &mut Vec<Msg>) {
    let Some(k) = &mut d.keys else { return };
    tab_bar(ui, |ui| {
        for (t, icon, name) in [
            (KeysTab::ByServer, icons::DESKTOP, "By server"),
            (KeysTab::ByKey, icons::KEY, "By public key"),
            (KeysTab::AddRevoke, icons::PLUS, "Add / revoke"),
            (KeysTab::MyKeys, icons::KEY, "My keys"),
            (KeysTab::AllAccounts, icons::SHIELD, "All accounts"),
        ] {
            if tab(ui, k.tab == t, il(icon, name)).clicked() {
                out.push(Msg::AkTab(t));
            }
        }
        ui.separator();
        let loading = m
            .auth_keys
            .values()
            .filter(|v| **v == AkHost::Loading)
            .count();
        if ui
            .button(il(icons::REFRESH, "Refresh"))
            .on_hover_text("Read ~/.ssh/authorized_keys on every SSH host again (read-only)")
            .clicked()
        {
            out.push(Msg::AkLoad(None));
        }
        if loading > 0 {
            ui.spinner();
            ui.label(RichText::new(format!("reading {loading} host(s)…")).weak());
        }
    });
    match k.tab {
        KeysTab::ByServer => by_server(ui, m, k, &mut d.tables, out),
        KeysTab::ByKey => by_key(ui, m, k, &mut d.tables, out),
        KeysTab::MyKeys => super::mykeys::my_keys(ui, m, &mut k.mine, &mut d.tables, out),
        KeysTab::AllAccounts => all_accounts(ui, m, &mut d.tables, out),
        KeysTab::AddRevoke => {
            egui::ScrollArea::vertical()
                .id_salt("keys-window")
                .auto_shrink(false)
                .show(ui, |ui| body(ui, m, k, out));
        }
    }
}

fn filter_box(ui: &mut egui::Ui, k: &mut KeysDraft, hint: &str) {
    ui.add(
        egui::TextEdit::singleline(&mut k.list_filter)
            .hint_text(format!("{} {hint}", icons::SEARCH))
            .desired_width(220.0),
    );
}

fn hit(filter: &str, texts: &[&str]) -> bool {
    let f = filter.trim().to_lowercase();
    f.is_empty() || texts.iter().any(|t| t.to_lowercase().contains(&f))
}

/// Left: SSH hosts with their key count; right: the chosen host's keys.
fn by_server(
    ui: &mut egui::Ui,
    m: &Model,
    k: &mut KeysDraft,
    tables: &mut std::collections::BTreeMap<String, telepad_app::grid::TableState>,
    out: &mut Vec<Msg>,
) {
    let (ok, bad) = (usage_color(10.0), usage_color(95.0));
    let running = m.key_run.as_ref().is_some_and(|r| r.running());
    filter_box(ui, k, "server");
    ui.add_space(4.0);
    let hosts: Vec<&str> = m
        .hosts
        .iter()
        .filter(|h| key_selectable(&h.entry))
        .map(|h| h.entry.alias.as_str())
        .filter(|a| hit(&k.list_filter, &[a]))
        .collect();
    if k.server.is_none() {
        k.server = hosts.first().map(|a| a.to_string());
    }
    ui.columns(2, |cols| {
        egui::ScrollArea::vertical()
            .id_salt("ak-servers")
            .auto_shrink(false)
            .show(&mut cols[0], |ui| {
                for a in &hosts {
                    let state = match m.auth_keys.get(*a) {
                        Some(AkHost::Ready(h)) if h.missing => "no file".to_string(),
                        Some(AkHost::Ready(h)) => format!("{} key(s)", h.keys.len()),
                        Some(AkHost::Loading) => "reading…".into(),
                        Some(AkHost::Failed(_)) => format!("{} failed", icons::WARNING),
                        None => "—".into(),
                    };
                    let sel = k.server.as_deref() == Some(*a);
                    let r = ui.selectable_label(sel, format!("{}  {a}   {state}", icons::DESKTOP));
                    if r.clicked() {
                        k.server = Some(a.to_string());
                    }
                }
            });
        let ui = &mut cols[1];
        let Some(alias) = k.server.clone() else {
            ui.label(RichText::new("No SSH host.").weak());
            return;
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(il(icons::DESKTOP, &alias)).strong());
            if act_button(ui, !running, Act::Add, &il(icons::PLUS, "Add key"))
                .on_hover_text("Paste a key to add on this server")
                .clicked()
            {
                out.push(Msg::AkPrepare {
                    action: KeyAction::Add,
                    line: String::new(),
                    aliases: vec![alias.clone()],
                });
            }
            if act_button(ui, true, Act::Edit, &il(icons::EDIT, "Edit file"))
                .on_hover_text(
                    "Open ~/.ssh/authorized_keys of this server in the editor (saved only on Save)",
                )
                .clicked()
            {
                out.push(Msg::Files(telepad_app::files::FmMsg::OpenFile {
                    alias: alias.clone(),
                    rel: ".ssh/authorized_keys".into(),
                }));
            }
            if ui
                .small_button(icons::REFRESH)
                .on_hover_text("Read this server again")
                .clicked()
            {
                out.push(Msg::AkLoad(Some(vec![alias.clone()])));
            }
        });
        match m.auth_keys.get(&alias) {
            None | Some(AkHost::Loading) => {
                ui.spinner();
            }
            Some(AkHost::Failed(e)) => {
                ui.colored_label(bad, format!("{} {e}", icons::X_CIRCLE));
            }
            Some(AkHost::Ready(h)) => {
                if h.missing {
                    ui.label(
                        RichText::new(
                            "~/.ssh/authorized_keys does not exist: no key is authorized.",
                        )
                        .weak(),
                    );
                }
                if h.unreadable > 0 {
                    ui.label(
                        RichText::new(format!(
                            "{} line(s) that are not keys (left alone)",
                            h.unreadable
                        ))
                        .weak()
                        .small(),
                    );
                }
                server_keys(ui, m, h, &alias, running, ok, tables, out);
            }
        }
    });
}

/// Why a key cannot be revoked from here, if it cannot.
fn revoke_block(login: bool, supported: bool, running: bool) -> Option<&'static str> {
    if login {
        Some("Telepad logs in to this host with this key: revoking it would lock Telepad out")
    } else if !supported {
        Some("Telepad does not manage this key type")
    } else if running {
        Some("A key run is in progress")
    } else {
        None
    }
}

/// The keys of one server as a table (#153): group (#85), type, comment,
/// fingerprint, options, Telepad's use; Revoke per row.
#[allow(clippy::too_many_arguments)]
fn server_keys(
    ui: &mut egui::Ui,
    m: &Model,
    h: &telepad_core::authorized_keys::HostKeys,
    alias: &str,
    running: bool,
    ok: egui::Color32,
    tables: &mut std::collections::BTreeMap<String, telepad_app::grid::TableState>,
    out: &mut Vec<Msg>,
) {
    use crate::table::{self, Col, Ev, Kind, Spec};
    let keys: Vec<&AuthKey> = h.keys.iter().collect();
    let flags: Vec<(bool, bool)> = keys
        .iter()
        .map(|ak| {
            let fp = ak.key.fingerprint();
            (h.login.contains(&fp), m.telepad_key.get(alias) == Some(&fp))
        })
        .collect();
    let cols = [
        Col::new("Group"),
        Col::new("Type"),
        Col::new("Comment"),
        Col::new("Fingerprint").mono(),
        Col::new("Options"),
        Col::new("Telepad"),
        Col::action(""),
    ];
    let cells: Vec<Vec<String>> = keys
        .iter()
        .zip(&flags)
        .map(|(ak, (login, used))| {
            let mut t = Vec::new();
            if *login {
                t.push("logs in with this key");
            }
            if *used {
                t.push("last used");
            }
            vec![
                ak.group.clone().unwrap_or_default(),
                ak.key.kind.clone(),
                ak.key.comment.clone(),
                ak.key.fingerprint(),
                ak.options.clone(),
                t.join(", "),
                String::new(),
            ]
        })
        .collect();
    let title = format!("Authorized keys on {alias}");
    let spec = Spec::new(("ak-keys", alias), &title, &cols).kind(Kind::Fill);
    let revoke = |ak: &AuthKey, out: &mut Vec<Msg>| {
        out.push(Msg::AkPrepare {
            action: KeyAction::Revoke,
            line: ak.key.line(),
            aliases: vec![alias.to_string()],
        });
    };
    let o = table::show(
        ui,
        &spec,
        table::state_in(tables, format!("ak-keys:{alias}")),
        &cells,
        |ui, ev| match ev {
            Ev::Cell { row, col } => {
                let ak = keys[row];
                let (login, used) = flags[row];
                match col {
                    0 => table::weak(
                        ui,
                        if cells[row][0].is_empty() {
                            "No group"
                        } else {
                            &cells[row][0]
                        },
                    ),
                    1 => {
                        ui.label(RichText::new(&ak.key.kind).strong());
                    }
                    2 => table::text(
                        ui,
                        if ak.key.comment.is_empty() {
                            "(no comment)"
                        } else {
                            &ak.key.comment
                        },
                    ),
                    3 => table::mono(ui, &cells[row][3]),
                    4 => table::weak(ui, &ak.options),
                    5 => {
                        if login {
                            ui.colored_label(ok, format!("{} login", icons::LOCK))
                                .on_hover_text("Telepad logs in with this key");
                        }
                        if used {
                            ui.colored_label(ok, icons::CHECK).on_hover_text(
                            "sshd accepted this key for Telepad's login (seen on the host's Log info page)",
                        );
                        }
                    }
                    _ => {
                        let why = revoke_block(login, ak.supported, running);
                        let r =
                            act_small(ui, why.is_none(), Act::Danger, &il(icons::TRASH, "Revoke"));
                        let r = match why {
                            Some(w) => r.on_disabled_hover_text(w),
                            None => r.on_hover_text(format!(
                                "Remove this key from {alias} (asks for \"revoke\")"
                            )),
                        };
                        if r.clicked() {
                            revoke(ak, out);
                        }
                    }
                }
            }
            Ev::Menu { row, .. } => {
                let ak = keys[row];
                let why = revoke_block(flags[row].0, ak.supported, running);
                if ui
                    .add_enabled(
                        why.is_none(),
                        egui::Button::new(crate::widgets::act_text(
                            Act::Danger,
                            &il(icons::TRASH, "Revoke…"),
                        )),
                    )
                    .clicked()
                {
                    revoke(ak, out);
                    ui.close();
                }
                if ui.button(il(icons::COPY, "Copy public key")).clicked() {
                    ui.ctx().copy_text(ak.key.line());
                    ui.close();
                }
            }
            Ev::HeaderMenu => {}
        },
    );
    out.extend(o.msgs);
}

/// Every key (by fingerprint) and the servers that have it.
fn by_key(
    ui: &mut egui::Ui,
    m: &Model,
    k: &mut KeysDraft,
    tables: &mut std::collections::BTreeMap<String, telepad_app::grid::TableState>,
    out: &mut Vec<Msg>,
) {
    let ok = usage_color(10.0);
    let running = m.key_run.as_ref().is_some_and(|r| r.running());
    filter_box(ui, k, "comment, fingerprint or server");
    ui.add_space(4.0);
    let all = key_holders(m);
    if all.is_empty() {
        ui.label(RichText::new("No keys read yet (Refresh).").weak());
        return;
    }
    let ssh: Vec<String> = m
        .hosts
        .iter()
        .filter(|h| key_selectable(&h.entry))
        .map(|h| h.entry.alias.clone())
        .collect();
    use crate::table::{self, Col, Ev, Spec};
    let list: Vec<_> = all
        .iter()
        .filter(|kh| {
            let mut texts: Vec<&str> = vec![&kh.fingerprint, &kh.key.kind];
            texts.extend(kh.comments.iter().map(String::as_str));
            texts.extend(kh.groups.iter().map(String::as_str));
            texts.extend(kh.hosts.iter().map(|(a, _)| a.as_str()));
            hit(&k.list_filter, &texts)
        })
        .collect();
    let cols = [
        Col::new("Type"),
        Col::new("Comment").initial(220.0),
        Col::new("Group"),
        Col::new("Servers"),
        Col::new("Fingerprint").mono(),
        Col::action(""),
    ];
    let cells: Vec<Vec<String>> = list
        .iter()
        .map(|kh| {
            vec![
                kh.key.kind.clone(),
                kh.comments.join(" · "),
                kh.groups.join(", "),
                kh.hosts.len().to_string(),
                kh.fingerprint.clone(),
                String::new(),
            ]
        })
        .collect();
    let add = |kh: &telepad_app::KeyHolders, out: &mut Vec<Msg>| {
        // Pick the servers in Add / revoke; none chosen yet.
        out.push(Msg::AkPrepare {
            action: KeyAction::Add,
            line: kh.key.line(),
            aliases: Vec::new(),
        });
    };
    let can_add = |kh: &telepad_app::KeyHolders| {
        kh.supported && !running && ssh.iter().any(|a| !kh.hosts.iter().any(|(h, _)| h == a))
    };
    let selected = list
        .iter()
        .position(|kh| k.open_key.as_deref() == Some(kh.fingerprint.as_str()));
    let h = (ui.available_height() * if selected.is_some() { 0.6 } else { 1.0 }).max(120.0);
    let o = ui
        .allocate_ui(egui::vec2(ui.available_width(), h), |ui| {
            let spec = Spec::new("ak-by-key", "Public keys", &cols)
                .kind(crate::table::Kind::Fill)
                .selected(selected);
            table::show(
                ui,
                &spec,
                table::state_in(tables, "ak-by-key"),
                &cells,
                |ui, ev| match ev {
                    Ev::Cell { row, col } => {
                        let kh = list[row];
                        match col {
                            0 => {
                                ui.label(RichText::new(&kh.key.kind).strong());
                            }
                            1 => table::text(
                                ui,
                                if kh.comments.is_empty() {
                                    "(no comment)"
                                } else {
                                    &cells[row][1]
                                },
                            ),
                            2 => table::weak(
                                ui,
                                if kh.groups.is_empty() {
                                    "No group"
                                } else {
                                    &cells[row][2]
                                },
                            ),
                            4 => table::mono(ui, &kh.fingerprint),
                            5 => {
                                if act_small(
                                    ui,
                                    can_add(kh),
                                    Act::Add,
                                    &il(icons::PLUS, "Add to server…"),
                                )
                                .on_hover_text(
                                    "Choose more servers for this key (asks for \"add\")",
                                )
                                .clicked()
                                {
                                    add(kh, out);
                                }
                            }
                            c => table::text(ui, &cells[row][c]),
                        }
                    }
                    Ev::Menu { row, .. } => {
                        let kh = list[row];
                        if ui
                            .add_enabled(
                                can_add(kh),
                                egui::Button::new(crate::widgets::act_text(
                                    Act::Add,
                                    &il(icons::PLUS, "Add to server…"),
                                )),
                            )
                            .clicked()
                        {
                            add(kh, out);
                            ui.close();
                        }
                        if ui.button(il(icons::COPY, "Copy public key")).clicked() {
                            ui.ctx().copy_text(kh.key.line());
                            ui.close();
                        }
                    }
                    Ev::HeaderMenu => {}
                },
            )
        })
        .inner;
    if let Some((r, _)) = o.clicked {
        let fp = list[r].fingerprint.clone();
        k.open_key = (k.open_key.as_deref() != Some(fp.as_str())).then_some(fp);
    }
    out.extend(o.msgs);
    let Some(kh) = selected.map(|i| list[i]) else {
        ui.label(RichText::new("Click a key to see its servers.").weak());
        return;
    };
    ui.separator();
    ui.label(
        RichText::new(format!(
            "{} {} — on {} server(s)",
            kh.key.kind,
            kh.fingerprint,
            kh.hosts.len()
        ))
        .strong(),
    );
    egui::ScrollArea::vertical()
        .id_salt("ak-by-key-servers")
        .auto_shrink(false)
        .show(ui, |ui| {
            for (alias, login) in &kh.hosts {
                ui.horizontal(|ui| {
                    ui.label(il(icons::DESKTOP, alias));
                    if *login {
                        ui.colored_label(ok, format!("{} login key", icons::LOCK));
                    }
                    if m.telepad_key.get(alias) == Some(&kh.fingerprint) {
                        ui.colored_label(ok, format!("{} last used by Telepad", icons::CHECK))
                            .on_hover_text("sshd accepted this key for Telepad's login (seen on the host's Log info page)");
                    }
                    let why = if *login {
                        Some("Telepad logs in to this host with this key")
                    } else if !kh.supported {
                        Some("Telepad does not manage this key type")
                    } else if running {
                        Some("A key run is in progress")
                    } else {
                        None
                    };
                    let r = act_small(ui, why.is_none(), Act::Danger, &il(icons::TRASH, "Revoke"));
                    let r = match why {
                        Some(w) => r.on_disabled_hover_text(w),
                        None => r,
                    };
                    if r.clicked() {
                        out.push(Msg::AkPrepare {
                            action: KeyAction::Revoke,
                            line: kh.key.line(),
                            aliases: vec![alias.clone()],
                        });
                    }
                });
            }
            let others: Vec<String> = kh
                .hosts
                .iter()
                .filter(|(_, l)| !l)
                .map(|(a, _)| a.clone())
                .collect();
            if kh.supported
                && others.len() > 1
                && act_small(
                    ui,
                    !running,
                    Act::Danger,
                    &il(icons::TRASH, &format!("Revoke on all {} servers", others.len())),
                )
                .on_hover_text("Not on servers Telepad logs in to with it")
                .clicked()
            {
                out.push(Msg::AkPrepare {
                    action: KeyAction::Revoke,
                    line: kh.key.line(),
                    aliases: others,
                });
            }
        });
}

fn body(ui: &mut egui::Ui, m: &Model, k: &mut KeysDraft, out: &mut Vec<Msg>) {
    let (ok, bad) = (usage_color(10.0), usage_color(95.0));
    let running = m.key_run.as_ref().is_some_and(|r| r.running());

    ui.label("Paste one public key — the line from a .pub file, never the private key:");
    ui.add_enabled(
        k.confirm.is_none(),
        egui::TextEdit::multiline(&mut k.text)
            .code_editor()
            .desired_rows(2)
            .desired_width(f32::INFINITY)
            .hint_text("ssh-ed25519 AAAA… alice@example.com"),
    );
    let key = PublicKey::parse(&k.text);
    match &key {
        Ok(key) => {
            ui.colored_label(
                ok,
                format!(
                    "{} {}  ·  {}  ·  {}",
                    icons::CHECK_CIRCLE,
                    key.kind,
                    key.fingerprint(),
                    if key.comment.is_empty() {
                        "(no comment)"
                    } else {
                        &key.comment
                    }
                ),
            );
        }
        Err(e) if !k.text.trim().is_empty() => {
            ui.colored_label(bad, format!("{} {e}", icons::X_CIRCLE));
        }
        Err(_) => {}
    }

    // Group for Add (#85): an existing one or a new name; empty = no group.
    ui.horizontal_wrapped(|ui| {
        ui.label("Group (for Add):");
        ui.add(
            egui::TextEdit::singleline(&mut k.group)
                .desired_width(160.0)
                .hint_text("no group"),
        );
        let known = telepad_app::key_groups(m);
        if !known.is_empty() {
            egui::ComboBox::from_id_salt("ak-group-pick")
                .selected_text("pick…")
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(k.group.is_empty(), "No group")
                        .clicked()
                    {
                        k.group.clear();
                    }
                    for g in known {
                        if ui.selectable_label(k.group == g, &g).clicked() {
                            k.group = g;
                        }
                    }
                });
        }
        ui.label(
            RichText::new(
                "the key goes under the # line with this name (created at the end if new)",
            )
            .weak()
            .small(),
        );
    });
    ui.separator();
    host_picker(ui, m, k, out);
    ui.separator();

    let chosen = k.chosen(m);
    if let Some(action) = k.confirm {
        ui.colored_label(
            bad,
            RichText::new(format!(
                "{} {} on {} host(s)",
                icons::WARNING,
                action.title(),
                chosen.len()
            ))
            .strong(),
        );
        if let Ok(key) = &key {
            ui.label(RichText::new(format!("{}  {}", key.fingerprint(), key.comment)).monospace());
        }
        ui.label("This changes ~/.ssh/authorized_keys of the login user on each of these hosts:");
        let names: Vec<&str> = chosen.iter().map(|h| h.alias.as_str()).collect();
        egui::ScrollArea::vertical()
            .id_salt("key-confirm-hosts")
            .max_height(90.0)
            .show(ui, |ui| ui.label(RichText::new(names.join(", ")).strong()));
        let word = action.word();
        ui.horizontal(|ui| {
            ui.label(format!("Type {word} to confirm:"));
            let field = ui.add(egui::TextEdit::singleline(&mut k.typed).desired_width(90.0));
            if !field.has_focus() && k.typed.is_empty() {
                field.request_focus();
            }
            let ready = k.typed.trim() == word;
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if act_button(
                ui,
                ready,
                key_act(action),
                &il(key_icon(action), action.title()),
            )
            .clicked()
                || (ready && enter)
            {
                out.push(Msg::KeysRun);
            }
            if ui.button("Cancel").clicked() {
                out.push(Msg::KeysConfirmCancel);
            }
        });
    } else {
        let can = key.is_ok() && !chosen.is_empty() && !running;
        ui.horizontal(|ui| {
            for action in [KeyAction::Add, KeyAction::Revoke] {
                if act_button(
                    ui,
                    can,
                    key_act(action),
                    &il(key_icon(action), action.title()),
                )
                .clicked()
                {
                    out.push(Msg::KeysAsk(action));
                }
            }
            if ui.button("Close").clicked() {
                out.push(Msg::KeysClose);
            }
        });
    }

    results(ui, m, ok, bad);
}

/// Filter, header checkbox (all / none) and one checkbox per host.
fn host_picker(ui: &mut egui::Ui, m: &Model, k: &mut KeysDraft, out: &mut Vec<Msg>) {
    let listed = k.listed(m);
    let selectable: Vec<i64> = listed
        .iter()
        .map(|&i| &m.hosts[i].entry)
        .filter(|e| key_selectable(e))
        .filter_map(|e| e.id)
        .collect();
    let on = selectable
        .iter()
        .filter(|id| k.selected.contains(id))
        .count();
    let all = !selectable.is_empty() && on == selectable.len();
    let locked = k.confirm.is_some();

    ui.horizontal(|ui| {
        let mut header = all;
        let resp = ui.add_enabled(
            !locked && !selectable.is_empty(),
            egui::Checkbox::new(&mut header, "Select all").indeterminate(on > 0 && !all),
        );
        if resp.clicked() {
            out.push(Msg::KeysSelectAll(!all));
        }
        ui.add_enabled(
            !locked,
            egui::TextEdit::singleline(&mut k.filter)
                .hint_text(format!("{} filter hosts", icons::SEARCH))
                .desired_width(200.0),
        );
        ui.label(RichText::new(format!("{} selected", k.chosen(m).len())).strong());
    });
    egui::ScrollArea::vertical()
        .id_salt("key-hosts")
        .max_height(240.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            if listed.is_empty() {
                ui.label(RichText::new("No host matches the filter").weak());
            }
            for i in listed {
                let e = &m.hosts[i].entry;
                let Some(id) = e.id else { continue };
                let mut on = k.selected.contains(&id) && key_selectable(e);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            !locked && key_selectable(e),
                            egui::Checkbox::new(&mut on, &e.alias),
                        )
                        .clicked()
                    {
                        out.push(Msg::KeysToggle(id));
                    }
                    let target = if e.hostname.is_empty() {
                        &e.alias
                    } else {
                        &e.hostname
                    };
                    let who = if e.user.is_empty() {
                        target.clone()
                    } else {
                        format!("{}@{target}", e.user)
                    };
                    ui.label(RichText::new(who).weak().small());
                    if e.access == Access::Rdp {
                        ui.label(RichText::new("RDP only — no SSH").weak().small());
                    }
                });
            }
        });
}

fn results(ui: &mut egui::Ui, m: &Model, ok: egui::Color32, bad: egui::Color32) {
    let Some(run) = &m.key_run else { return };
    ui.separator();
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!(
                "{} {}  ·  {}/{} done",
                run.action.title(),
                run.fingerprint,
                run.finished(),
                run.results.len()
            ))
            .strong(),
        );
        if run.running() {
            ui.spinner();
        }
    });
    // No own scroll area: the window's scroll area holds the whole list.
    egui::Grid::new("key-results-grid")
        .num_columns(2)
        .spacing([12.0, 4.0])
        .show(ui, |ui| {
            for (alias, r) in &run.results {
                ui.label(alias);
                match r {
                    None => ui.label(RichText::new("running…").weak()),
                    Some(r) if r.ok() => {
                        ui.colored_label(ok, format!("{} {}", icons::CHECK_CIRCLE, r.text()))
                    }
                    Some(r) => ui.colored_label(bad, format!("{} {}", icons::X_CIRCLE, r.text())),
                };
                ui.end_row();
            }
        });
}

/// Add is green, Revoke red (#76).
fn key_act(action: KeyAction) -> Act {
    match action {
        KeyAction::Add => Act::Add,
        KeyAction::Revoke => Act::Danger,
    }
}

fn key_icon(action: KeyAction) -> &'static str {
    match action {
        KeyAction::Add => icons::PLUS,
        KeyAction::Revoke => icons::TRASH,
    }
}

/// Keys of every account on every host (#237), from the security read:
/// read-only; Add / revoke changes only the login user's file.
fn all_accounts(
    ui: &mut egui::Ui,
    m: &Model,
    tables: &mut std::collections::BTreeMap<String, telepad_app::grid::TableState>,
    out: &mut Vec<Msg>,
) {
    use crate::table::{self, Col, Ev, Kind, Spec};
    use telepad_core::security::baseline::{Diff, key_item};
    ui.label(
        RichText::new(
            "Keys in authorized_keys of every account with a home folder, from each host's security read \
             (every 6 hours; reading other accounts needs root or the security read helper). Read-only: \
             Add / revoke changes only the login user's file.",
        )
        .weak(),
    );
    let mut rows: Vec<(String, &telepad_core::security::AccountKey)> = Vec::new();
    for h in &m.hosts {
        if let Some(s) = h.shown().and_then(|r| r.sec_slow.as_ref()) {
            rows.extend(s.keys.iter().map(|k| (h.entry.alias.clone(), k)));
        }
    }
    let cols = [
        Col::new("Host"),
        Col::new("Account"),
        Col::new("Shell"),
        Col::new("Type"),
        Col::new("Fingerprint").mono(),
        Col::new("Comment"),
        Col::new("Options"),
        Col::new("File"),
        Col::new("Approved"),
    ];
    let cells: Vec<Vec<String>> = rows
        .iter()
        .map(|(a, k)| {
            let approved = match m.security.baselines.get(a) {
                None => "not yet",
                Some(b) if b.is_empty() => "not yet",
                Some(b) if b.diff(&key_item(k)) == Diff::Same => "yes",
                Some(_) => "NEW",
            };
            vec![
                a.clone(),
                k.user.clone(),
                k.shell.clone(),
                k.kind.clone(),
                k.fingerprint.clone(),
                k.comment.clone(),
                k.options.clone(),
                k.path.clone(),
                approved.into(),
            ]
        })
        .collect();
    let spec = Spec::new("keys-all-accounts", "SSH keys of all accounts", &cols).kind(Kind::Paged);
    let st = table::state_in(tables, "keys-all-accounts");
    let o = table::show(ui, &spec, st, &cells, |ui, ev| {
        if let Ev::Cell { row, col } = ev {
            if col == 8 && cells[row][8] == "NEW" {
                ui.colored_label(usage_color(95.0), "NEW");
            } else if col == 2 && !rows[row].1.login_shell() {
                ui.colored_label(usage_color(80.0), &cells[row][2]);
            } else {
                table::text(ui, &cells[row][col]);
            }
        }
    });
    if let Some((r, _)) = o.double_clicked {
        out.push(Msg::Security(telepad_app::security::ScMsg::OpenHost(
            rows[r].0.clone(),
        )));
    }
    out.extend(o.msgs);
    if rows.is_empty() {
        ui.label(RichText::new("No keys read yet: they come with each host's next slow read (Refresh reads it now).").weak());
    }
}
