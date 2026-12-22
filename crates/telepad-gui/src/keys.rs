//! Authorized keys page (#49, #78): what each host's
//! `~/.ssh/authorized_keys` holds, by server or by public key, with revoke /
//! add shortcuts, and the Add / revoke form with its typed confirmation.

use std::rc::Rc;

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::Disableable;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_app::files::FmMsg;
use telepad_app::security::ScMsg;
use telepad_app::{
    AkHost, Drafts, KeyHolders, KeysDraft, KeysTab, Msg, key_holders, key_selectable,
};
use telepad_core::authorized_keys::{AuthKey, HostKeys, KeyAction, PublicKey};
use telepad_core::config::Access;

use crate::icons::{self, icon, label};
use crate::menu::Item;
use crate::table::{Col, Kind, Table};
use crate::theme::pal;
use crate::turn::Spinner;
use crate::ui::{Act, P, wrap};

/// Changes the page's draft, when it is open.
fn on_keys(d: &mut Drafts, f: impl FnOnce(&mut KeysDraft)) {
    if let Some(k) = &mut d.keys {
        f(k);
    }
}

pub fn page(p: &P<'_>) -> AnyElement {
    let Some(k) = &p.d.keys else {
        return div().into_any_element();
    };
    let tabs = [
        (KeysTab::ByServer, icons::DESKTOP, "By server"),
        (KeysTab::ByKey, icons::KEY, "By public key"),
        (KeysTab::AddRevoke, icons::PLUS, "Add / revoke"),
        (KeysTab::MyKeys, icons::KEY, "My keys"),
        (KeysTab::AllAccounts, icons::SHIELD, "All accounts"),
    ]
    .map(|(t, glyph, name)| (glyph, name, k.tab == t, Msg::AkTab(t)));
    let loading =
        p.m.auth_keys
            .values()
            .filter(|v| **v == AkHost::Loading)
            .count();
    let bar = p
        .tabs(tabs)
        .child(
            p.button("ak-refresh", icons::REFRESH, "Refresh")
                .tooltip("Read ~/.ssh/authorized_keys on every SSH host again (read-only)")
                .on_click(p.send(Msg::AkLoad(None))),
        )
        .when(loading > 0, |d| {
            d.child(Spinner::new())
                .child(p.note(format!("reading {loading} host(s)…")))
        });
    let page = div().size_full().flex().flex_col().gap_2().child(bar);
    match k.tab {
        KeysTab::ByServer => page.children(by_server(p, k)),
        KeysTab::ByKey => page.children(by_key(p, k)),
        KeysTab::MyKeys => page.children(crate::mykeys::tab(p, &k.mine)),
        KeysTab::AllAccounts => page.children(all_accounts(p)),
        KeysTab::AddRevoke => page.child(
            div()
                .id("keys-form")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_2()
                .pr_2()
                .children(form(p, k)),
        ),
    }
    .into_any_element()
}

fn running(p: &P<'_>) -> bool {
    p.m.key_run.as_ref().is_some_and(|r| r.running())
}

fn list_filter(p: &P<'_>, k: &KeysDraft, hint: &'static str) -> AnyElement {
    div()
        .w(px(260.))
        .child(
            p.field("ak-filter", &k.list_filter, |d, t| {
                on_keys(d, |k| k.list_filter = t);
            })
            .placeholder(hint),
        )
        .into_any_element()
}

fn hit(filter: &str, texts: &[&str]) -> bool {
    let f = filter.trim().to_lowercase();
    f.is_empty() || texts.iter().any(|t| t.to_lowercase().contains(&f))
}

/// Left: SSH hosts with their key count; right: the chosen host's keys.
fn by_server(p: &P<'_>, k: &KeysDraft) -> Vec<AnyElement> {
    let m = p.m;
    let hosts: Vec<&str> = m
        .hosts
        .iter()
        .filter(|h| key_selectable(&h.entry))
        .map(|h| h.entry.alias.as_str())
        .filter(|a| hit(&k.list_filter, &[a]))
        .collect();
    let chosen = k.server.as_deref().or_else(|| hosts.first().copied());
    let t = p.cx.theme();
    let list = div()
        .id("ak-servers")
        .w(px(230.))
        .flex_none()
        .h_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap_0p5()
        .children(hosts.iter().enumerate().map(|(n, a)| {
            let state = match m.auth_keys.get(*a) {
                Some(AkHost::Ready(h)) if h.missing => "no file".to_string(),
                Some(AkHost::Ready(h)) => format!("{} key(s)", h.keys.len()),
                Some(AkHost::Loading) => "reading…".into(),
                Some(AkHost::Failed(_)) => "failed".into(),
                None => "—".into(),
            };
            let name = a.to_string();
            div()
                .id(("ak-server", n))
                .role(Role::ListItem)
                .aria_label(format!("Server {a}"))
                .flex()
                .items_center()
                .gap_2()
                .h(px(28.))
                .px_2()
                .rounded(px(4.))
                .cursor_pointer()
                .map(|d| {
                    if chosen == Some(*a) {
                        d.bg(t.table_active)
                    } else {
                        d.hover(|s| s.bg(t.accent))
                    }
                })
                .child(icon(icons::DESKTOP))
                .child(div().flex_1().truncate().child(name.clone()))
                .child(p.note(state).text_size(px(12.)))
                .on_click(p.edit(move |d, _: &ClickEvent| {
                    on_keys(d, |k| k.server = Some(name.clone()));
                }))
                .test_support()
        }));
    let right = match chosen {
        Some(alias) => server(p, alias),
        None => vec![p.note("No SSH host.").into_any_element()],
    };
    vec![
        list_filter(p, k, "Search server"),
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .gap_3()
            .child(list)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(right),
            )
            .into_any_element(),
    ]
}

fn server(p: &P<'_>, alias: &str) -> Vec<AnyElement> {
    let name = || alias.to_string();
    let head = wrap()
        .child(label(icons::DESKTOP, name()).font_weight(FontWeight::SEMIBOLD))
        .child(
            p.act("ak-add", Act::Add, icons::PLUS, "Add key")
                .tooltip("Paste a key to add on this server")
                .disabled(running(p))
                .on_click(p.send(Msg::AkPrepare {
                    action: KeyAction::Add,
                    line: String::new(),
                    aliases: vec![name()],
                })),
        )
        .child(
            p.act("ak-edit", Act::Edit, icons::EDIT, "Edit file")
                .tooltip(
                    "Open ~/.ssh/authorized_keys of this server in the editor (saved only on Save)",
                )
                .on_click(p.send(Msg::Files(FmMsg::OpenFile {
                    alias: name(),
                    rel: ".ssh/authorized_keys".into(),
                }))),
        )
        .child(
            p.button("ak-again", icons::REFRESH, "Read again")
                .on_click(p.send(Msg::AkLoad(Some(vec![name()])))),
        );
    let mut v = vec![head.into_any_element()];
    match p.m.auth_keys.get(alias) {
        None | Some(AkHost::Loading) => v.push(Spinner::new().into_any_element()),
        Some(AkHost::Failed(e)) => v.push(p.danger(e.clone()).into_any_element()),
        Some(AkHost::Ready(h)) => {
            if h.missing {
                v.push(
                    p.note("~/.ssh/authorized_keys does not exist: no key is authorized.")
                        .into_any_element(),
                );
            }
            if h.unreadable > 0 {
                v.push(
                    p.note(format!(
                        "{} line(s) that are not keys (left alone)",
                        h.unreadable
                    ))
                    .text_size(px(12.))
                    .into_any_element(),
                );
            }
            v.push(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(server_keys(p, h, alias))
                    .into_any_element(),
            );
        }
    }
    v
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

fn revoke(line: String, aliases: Vec<String>) -> Msg {
    Msg::AkPrepare {
        action: KeyAction::Revoke,
        line,
        aliases,
    }
}

/// Revoke, or why not on hover.
fn revoke_button(
    p: &P<'_>,
    id: impl Into<ElementId>,
    text: &str,
    why: Option<&'static str>,
    msg: Msg,
) -> AnyElement {
    p.act(id, Act::Danger, icons::TRASH, text)
        .compact()
        .h(px(22.))
        .disabled(why.is_some())
        .tooltip(why.unwrap_or("Remove this key (asks for \"revoke\")"))
        .on_click(p.send(msg))
        .into_any_element()
}

/// The keys of one server: group (#85), type, comment, fingerprint, options,
/// Telepad's use, Revoke.
fn server_keys(p: &P<'_>, h: &HostKeys, alias: &str) -> Table {
    /// A key with "Telepad logs in with it" and "last used".
    type Row = (AuthKey, bool, bool);
    let rows: Rc<Vec<Row>> = Rc::new(
        h.keys
            .iter()
            .map(|k| {
                let fp = k.key.fingerprint();
                let used = p.m.telepad_key.get(alias) == Some(&fp);
                (k.clone(), h.login.contains(&fp), used)
            })
            .collect(),
    );
    let cells = rows
        .iter()
        .map(|(k, login, used)| {
            let telepad = [
                login.then_some("logs in with this key"),
                used.then_some("last used"),
            ];
            vec![
                k.group.clone().unwrap_or_default(),
                k.key.kind.clone(),
                k.key.comment.clone(),
                k.key.fingerprint(),
                k.options.clone(),
                telepad.into_iter().flatten().collect::<Vec<_>>().join(", "),
                String::new(),
            ]
        })
        .collect();
    let (owner, menu, menu_owner) = (alias.to_string(), rows.clone(), alias.to_string());
    Table::new(
        p,
        format!("ak-keys:{alias}"),
        format!("Authorized keys on {alias}"),
        vec![
            Col::new("Group"),
            Col::new("Type"),
            Col::new("Comment"),
            Col::new("Fingerprint").mono(),
            Col::new("Options"),
            Col::new("Telepad"),
            Col::action("", 96.),
        ],
        cells,
    )
    .kind(Kind::Fill)
    .row_h(28.)
    .cell(move |row, col, p| {
        let (k, login, used) = rows.get(row)?;
        let success: Hsla = pal(p.cx).success.into();
        Some(match col {
            0 => p
                .note(k.group.clone().unwrap_or_else(|| "No group".into()))
                .truncate()
                .into_any_element(),
            1 => div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(k.key.kind.clone())
                .into_any_element(),
            2 if k.key.comment.is_empty() => p.note("(no comment)").into_any_element(),
            5 => {
                let tip = if *used {
                    "sshd accepted this key for Telepad's login (seen on the host's Log info page)"
                } else {
                    "Telepad logs in with this key"
                };
                div()
                    .id(("telepad", row))
                    .flex()
                    .gap_1()
                    .text_color(success)
                    .when(*login, |d| d.child(label(icons::LOCK, "login")))
                    .when(*used, |d| d.child(icon(icons::CHECK)))
                    .when(*login || *used, |d| {
                        d.tooltip(move |w, cx| Tooltip::new(tip).build(w, cx))
                    })
                    .into_any_element()
            }
            6 => {
                let why = revoke_block(*login, k.supported, running(p));
                let msg = revoke(k.key.line(), vec![owner.clone()]);
                revoke_button(p, ("revoke", row), "Revoke", why, msg)
            }
            _ => return None,
        })
    })
    .menu(move |row, _, p| {
        let Some((k, login, _)) = menu.get(row) else {
            return Vec::new();
        };
        let ok = revoke_block(*login, k.supported, running(p)).is_none();
        let msg = revoke(k.key.line(), vec![menu_owner.clone()]);
        vec![
            Item::new(p, icons::TRASH, "Revoke…", msg)
                .color(pal(p.cx).danger)
                .enabled(ok),
            Item::copy(icons::COPY, "Copy public key", k.key.line()),
        ]
    })
}

/// Every key (by fingerprint) and the servers that have it.
fn by_key(p: &P<'_>, k: &KeysDraft) -> Vec<AnyElement> {
    let mut v = vec![list_filter(p, k, "Search comment, fingerprint or server")];
    let all = key_holders(p.m);
    if all.is_empty() {
        v.push(p.note("No keys read yet (Refresh).").into_any_element());
        return v;
    }
    let ssh: Vec<String> =
        p.m.hosts
            .iter()
            .filter(|h| key_selectable(&h.entry))
            .map(|h| h.entry.alias.to_string())
            .collect();
    let list: Rc<Vec<KeyHolders>> = Rc::new(
        all.into_iter()
            .filter(|kh| {
                let mut texts: Vec<&str> = vec![&kh.fingerprint, &kh.key.kind];
                texts.extend(kh.comments.iter().map(String::as_str));
                texts.extend(kh.groups.iter().map(String::as_str));
                texts.extend(kh.hosts.iter().map(|(a, _)| a.as_str()));
                hit(&k.list_filter, &texts)
            })
            .collect(),
    );
    let busy = running(p);
    // A server is left that does not have it.
    let can_add: Vec<bool> = list
        .iter()
        .map(|kh| {
            kh.supported && !busy && ssh.iter().any(|a| !kh.hosts.iter().any(|(h, _)| h == a))
        })
        .collect();
    let can_add = Rc::new(can_add);
    let add = |kh: &KeyHolders| Msg::AkPrepare {
        action: KeyAction::Add,
        line: kh.key.line(),
        // Picked in Add / revoke; none chosen yet.
        aliases: Vec::new(),
    };
    let selected = list
        .iter()
        .position(|kh| k.open_key.as_deref() == Some(kh.fingerprint.as_str()));
    let cells = list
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
    let (rows, menu, pick, core) = (list.clone(), list.clone(), list.clone(), p.core.clone());
    let menu_add = can_add.clone();
    let table = Table::new(
        p,
        "ak-by-key",
        "Public keys",
        vec![
            Col::new("Type"),
            Col::new("Comment").grow(),
            Col::new("Group"),
            Col::new("Servers"),
            Col::new("Fingerprint").mono(),
            Col::action("", 150.),
        ],
        cells,
    )
    .kind(Kind::Fill)
    .row_h(28.)
    .selected(move |r, _| Some(r) == selected)
    .cell(move |row, col, p| {
        let kh = rows.get(row)?;
        Some(match col {
            0 => div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(kh.key.kind.clone())
                .into_any_element(),
            1 if kh.comments.is_empty() => p.note("(no comment)").into_any_element(),
            2 if kh.groups.is_empty() => p.note("No group").into_any_element(),
            5 => p
                .act(("add-to", row), Act::Add, icons::PLUS, "Add to server…")
                .compact()
                .h(px(22.))
                .tooltip("Choose more servers for this key (asks for \"add\")")
                .disabled(!can_add[row])
                .on_click(p.send(add(kh)))
                .into_any_element(),
            _ => return None,
        })
    })
    .menu(move |row, _, p| {
        let Some(kh) = menu.get(row) else {
            return Vec::new();
        };
        vec![
            Item::new(p, icons::PLUS, "Add to server…", add(kh))
                .color(pal(p.cx).success)
                .enabled(menu_add[row]),
            Item::copy(icons::COPY, "Copy public key", kh.key.line()),
        ]
    })
    .on_row(move |e, _, cx| {
        let Some(fp) = pick.get(e.row).map(|kh| kh.fingerprint.clone()) else {
            return;
        };
        core.update(cx, |c, cx| {
            on_keys(&mut c.state.drafts, |k| {
                k.open_key = (k.open_key.as_deref() != Some(fp.as_str())).then_some(fp);
            });
            cx.notify();
        });
    });
    v.push(div().flex_1().min_h_0().child(table).into_any_element());
    match selected {
        Some(i) => v.push(key_servers(p, &list[i])),
        None => v.push(p.note("Click a key to see its servers.").into_any_element()),
    }
    v
}

/// The servers of the chosen key, with Revoke on each.
fn key_servers(p: &P<'_>, kh: &KeyHolders) -> AnyElement {
    let success: Hsla = pal(p.cx).success.into();
    let busy = running(p);
    let others: Vec<String> = kh
        .hosts
        .iter()
        .filter(|(_, login)| !login)
        .map(|(a, _)| a.clone())
        .collect();
    let all = (kh.supported && others.len() > 1).then(|| {
        let text = format!("Revoke on all {} servers", others.len());
        let why = busy.then_some("A key run is in progress");
        let msg = revoke(kh.key.line(), others);
        wrap().child(revoke_button(p, "revoke-all", &text, why, msg))
    });
    div()
        .id("key-servers")
        .flex_none()
        .max_h(px(220.))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap_1()
        .pt_1()
        .border_t_1()
        .border_color(p.cx.theme().border)
        .child(div().font_weight(FontWeight::SEMIBOLD).child(format!(
            "{} {} — on {} server(s)",
            kh.key.kind,
            kh.fingerprint,
            kh.hosts.len()
        )))
        .children(kh.hosts.iter().enumerate().map(|(n, (alias, login))| {
            let used = p.m.telepad_key.get(alias) == Some(&kh.fingerprint);
            let why = revoke_block(*login, kh.supported, busy);
            let msg = revoke(kh.key.line(), vec![alias.clone()]);
            wrap()
                .child(label(icons::DESKTOP, alias.clone()))
                .when(*login, |d| {
                    d.child(label(icons::LOCK, "login key").text_color(success))
                })
                .when(used, |d| {
                    d.child(label(icons::CHECK, "last used by Telepad").text_color(success))
                })
                .child(revoke_button(p, ("revoke-on", n), "Revoke", why, msg))
        }))
        .children(all)
        .into_any_element()
}

/// Add is green, Revoke red (#76).
fn look(action: KeyAction) -> (Act, &'static str) {
    match action {
        KeyAction::Add => (Act::Add, icons::PLUS),
        KeyAction::Revoke => (Act::Danger, icons::TRASH),
    }
}

/// Paste one key, pick hosts, type the confirmation word.
fn form(p: &P<'_>, k: &KeysDraft) -> Vec<AnyElement> {
    let c = pal(p.cx);
    let key = PublicKey::parse(&k.text);
    let locked = k.confirm.is_some();
    let what = match &key {
        Ok(key) => Some(p.color(
            c.success,
            format!(
                "{}  ·  {}  ·  {}",
                key.kind,
                key.fingerprint(),
                if key.comment.is_empty() {
                    "(no comment)"
                } else {
                    &key.comment
                }
            ),
        )),
        Err(e) if !k.text.trim().is_empty() => Some(p.danger(e.to_string())),
        Err(_) => None,
    };
    let known = telepad_app::key_groups(p.m);
    let groups: Vec<Item> = std::iter::once(String::new())
        .chain(known.iter().cloned())
        .map(|g| {
            let text = if g.is_empty() { "No group" } else { &g }.to_string();
            Item::edit(p, &text, k.group == g, move |d| {
                on_keys(d, |k| k.group = g.clone());
            })
        })
        .collect();
    let mut v = vec![
        "Paste one public key — the line from a .pub file, never the private key:"
            .into_any_element(),
        // The key being confirmed is not changed any more.
        if locked {
            p.mono(k.text.clone()).into_any_element()
        } else {
            p.field("ak-text", &k.text, |d, t| on_keys(d, |k| k.text = t))
                .placeholder("ssh-ed25519 AAAA… alice@example.com")
                .rows(3)
                .into_any_element()
        },
    ];
    v.extend(what.map(IntoElement::into_any_element));
    v.push(
        wrap()
            .child("Group (for Add):")
            .child(
                div().w(px(180.)).child(
                    p.field("ak-group", &k.group, |d, t| on_keys(d, |k| k.group = t))
                        .placeholder("no group"),
                ),
            )
            .when(!known.is_empty(), |d| {
                d.child(p.choice("ak-group-pick", "pick…", groups))
            })
            .child(
                p.note("the key goes under the # line with this name (created at the end if new)")
                    .text_size(px(12.)),
            )
            .into_any_element(),
    );
    v.extend(host_picker(p, k));
    let chosen = k.chosen(p.m);
    match k.confirm {
        Some(action) => v.extend(confirm(p, k, action, key.as_ref().ok(), &chosen)),
        None => {
            let can = key.is_ok() && !chosen.is_empty() && !running(p);
            v.push(
                wrap()
                    .children([KeyAction::Add, KeyAction::Revoke].map(|action| {
                        let (act, glyph) = look(action);
                        p.act(action.word(), act, glyph, action.title())
                            .disabled(!can)
                            .on_click(p.send(Msg::KeysAsk(action)))
                    }))
                    .child(
                        p.button("ak-close", icons::X, "Close page")
                            .on_click(p.send(Msg::KeysClose)),
                    )
                    .into_any_element(),
            );
        }
    }
    v.extend(results(p));
    v
}

fn confirm(
    p: &P<'_>,
    k: &KeysDraft,
    action: KeyAction,
    key: Option<&PublicKey>,
    chosen: &[&telepad_core::config::HostEntry],
) -> Vec<AnyElement> {
    let word = action.word();
    let ready = k.typed.trim() == word;
    let (act, glyph) = look(action);
    let names: Vec<&str> = chosen.iter().map(|h| h.alias.as_str()).collect();
    let run = p.sends(Msg::KeysRun);
    vec![
        label(
            icons::WARNING,
            format!("{} on {} host(s)", action.title(), chosen.len()),
        )
        .text_color(pal(p.cx).danger)
        .font_weight(FontWeight::SEMIBOLD)
        .into_any_element(),
        p.mono(key.map_or(String::new(), |k| {
            format!("{}  {}", k.fingerprint(), k.comment)
        }))
        .into_any_element(),
        "This changes ~/.ssh/authorized_keys of the login user on each of these hosts:"
            .into_any_element(),
        div()
            .id("confirm-hosts")
            .max_h(px(90.))
            .overflow_y_scroll()
            .font_weight(FontWeight::SEMIBOLD)
            .child(names.join(", "))
            .into_any_element(),
        wrap()
            .child(format!("Type {word} to confirm:"))
            .child(
                div().w(px(110.)).child(
                    p.field("ak-typed", &k.typed, |d, t| on_keys(d, |k| k.typed = t))
                        .focused()
                        .on_enter(move |cx| {
                            if ready {
                                run(cx);
                            }
                        }),
                ),
            )
            .child(
                p.act("ak-run", act, glyph, action.title())
                    .disabled(!ready)
                    .on_click(p.send(Msg::KeysRun)),
            )
            .child(
                p.button("ak-cancel", icons::X, "Cancel")
                    .on_click(p.send(Msg::KeysConfirmCancel)),
            )
            .into_any_element(),
    ]
}

/// Filter, a checkbox for all, and one per host.
fn host_picker(p: &P<'_>, k: &KeysDraft) -> Vec<AnyElement> {
    let m = p.m;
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
    let send_box = |msg: Msg| {
        let core = p.core.clone();
        move |_: &bool, _: &mut Window, cx: &mut App| {
            core.update(cx, |c, cx| c.send(msg.clone(), cx));
        }
    };
    let head = wrap()
        .child(
            Checkbox::new("ak-all")
                .label("Select all")
                .checked(all)
                .indeterminate(on > 0 && !all)
                .disabled(locked || selectable.is_empty())
                .on_click(send_box(Msg::KeysSelectAll(!all))),
        )
        .child(
            div().w(px(220.)).child(
                p.field("ak-host-filter", &k.filter, |d, t| {
                    on_keys(d, |k| k.filter = t);
                })
                .placeholder("Search hosts"),
            ),
        )
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(format!("{} selected", k.chosen(m).len())),
        );
    let empty = listed
        .is_empty()
        .then(|| p.note("No host matches the filter"));
    let rows = listed.into_iter().filter_map(|i| {
        let e = &m.hosts[i].entry;
        let id = e.id?;
        let target = if e.hostname.is_empty() {
            e.alias.as_str()
        } else {
            e.hostname.as_str()
        };
        let who = if e.user.is_empty() {
            target.to_string()
        } else {
            format!("{}@{target}", e.user)
        };
        let small = |t: String| p.note(t).text_size(px(12.));
        Some(
            wrap()
                .child(
                    Checkbox::new(("ak-host", i))
                        .label(e.alias.to_string())
                        .checked(k.selected.contains(&id) && key_selectable(e))
                        .disabled(locked || !key_selectable(e))
                        .on_click(send_box(Msg::KeysToggle(id))),
                )
                .child(small(who))
                .when(e.access == Access::Rdp, |d| {
                    d.child(small("RDP only — no SSH".into()))
                }),
        )
    });
    vec![
        head.into_any_element(),
        div()
            .id("ak-hosts")
            .flex_none()
            .max_h(px(240.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1()
            .children(empty)
            .children(rows)
            .into_any_element(),
    ]
}

fn results(p: &P<'_>) -> Vec<AnyElement> {
    let Some(run) = &p.m.key_run else {
        return Vec::new();
    };
    let success = pal(p.cx).success;
    let head = wrap()
        .pt_1()
        .child(div().font_weight(FontWeight::SEMIBOLD).child(format!(
            "{} {}  ·  {}/{} done",
            run.action.title(),
            run.fingerprint,
            run.finished(),
            run.results.len()
        )))
        .when(run.running(), |d| d.child(Spinner::new()));
    let rows = run
        .results
        .iter()
        .map(|(alias, r)| {
            let text = match r {
                None => p.note("running…"),
                Some(r) if r.ok() => p.color(success, r.text()),
                Some(r) => p.danger(r.text()),
            };
            (alias.clone().into(), text.into_any_element())
        })
        .collect();
    vec![
        head.into_any_element(),
        crate::ui::facts(rows).into_any_element(),
    ]
}

/// Keys of every account on every host (#237), from the security read.
fn all_accounts(p: &P<'_>) -> Vec<AnyElement> {
    use telepad_core::security::baseline::{Diff, key_item};
    let mut cells = Vec::new();
    let mut no_shell = Vec::new();
    for h in &p.m.hosts {
        let Some(s) = h.shown().and_then(|r| r.sec_slow.as_ref()) else {
            continue;
        };
        let alias = &h.entry.alias;
        for k in &s.keys {
            let approved = match p.m.security.baselines.get(alias.as_str()) {
                None => "not yet",
                Some(b) if b.is_empty() => "not yet",
                Some(b) if b.diff(&key_item(k)) == Diff::Same => "yes",
                Some(_) => "NEW",
            };
            no_shell.push(!k.login_shell());
            cells.push(vec![
                alias.to_string(),
                k.user.clone(),
                k.shell.clone(),
                k.kind.clone(),
                k.fingerprint.clone(),
                k.comment.clone(),
                k.options.clone(),
                k.path.clone(),
                approved.to_string(),
            ]);
        }
    }
    let empty = cells.is_empty().then(|| {
        p.note(
            "No keys read yet: they come with each host's next slow read (Refresh reads it now).",
        )
        .into_any_element()
    });
    let text = Rc::new(cells.clone());
    let hosts = text.clone();
    let table = Table::new(
        p,
        "keys-all-accounts",
        "SSH keys of all accounts",
        vec![
            Col::new("Host"),
            Col::new("Account"),
            Col::new("Shell"),
            Col::new("Type"),
            Col::new("Fingerprint").mono(),
            Col::new("Comment"),
            Col::new("Options"),
            Col::new("File"),
            Col::new("Approved"),
        ],
        cells,
    )
    .paged(p)
    .cell(move |row, col, p| {
        let t = text.get(row)?.get(col)?;
        match col {
            8 if t == "NEW" => Some(p.danger("NEW").into_any_element()),
            2 if no_shell[row] => Some(p.warning(t.clone()).truncate().into_any_element()),
            _ => None,
        }
    })
    .on_double(move |row, _, _| {
        let alias = hosts.get(row)?.first()?.clone();
        Some(Msg::Security(ScMsg::OpenHost(alias)))
    });
    let mut v = vec![
        p.note(
            "Keys in authorized_keys of every account with a home folder, from each host's \
             security read (every 6 hours; reading other accounts needs root or the security \
             read helper). Read-only: Add / revoke changes only the login user's file.",
        )
        .into_any_element(),
    ];
    v.extend(empty);
    v.push(div().flex_1().min_h_0().child(table).into_any_element());
    v
}
