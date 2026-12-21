//! My keys tab of the Authorized keys page (#101): this computer's key
//! pairs, Generate, Convert / Export and Import.

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::Disableable;
use gpui_kit::component::radio::Radio;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_app::mykeys::{
    ConvertForm, GenForm, MkMsg, MyKeysDraft, PassMode, authorized_on, used_by,
};
use telepad_app::{Drafts, Msg};
use telepad_core::local_keys::{GenType, LocalKey, Target, algorithm_of, unsupported};

use crate::icons::{self, icon, label};
use crate::menu::Item;
use crate::table::{Col, Kind, Table};
use crate::theme::pal;
use crate::ui::{Act, Dialog, Field, P, facts, wrap};

fn mk(m: MkMsg) -> Msg {
    Msg::MyKeys(m)
}

fn on_mine(d: &mut Drafts, f: impl FnOnce(&mut MyKeysDraft)) {
    if let Some(k) = &mut d.keys {
        f(&mut k.mine);
    }
}

fn name(k: &LocalKey) -> String {
    k.path.file_name().map_or_else(
        || k.path.display().to_string(),
        |n| n.to_string_lossy().to_string(),
    )
}

pub fn tab(p: &P<'_>, d: &MyKeysDraft) -> Vec<AnyElement> {
    let mine = &p.m.my_keys;
    let bar = wrap()
        .child(
            p.act("mk-new", Act::Add, icons::PLUS, "Generate key pair…")
                .tooltip("A new key pair with ssh-keygen (Ed25519 by default) in ~/.ssh")
                .on_click(p.send(mk(MkMsg::AskGenerate))),
        )
        .child(
            p.button("mk-import", icons::IMPORT, "Import…")
                .tooltip(
                    "Convert a key file in another format (PuTTY, PEM, PKCS#8, PKCS#12, JWK, DER) \
                     to OpenSSH",
                )
                .on_click(p.send(mk(MkMsg::PickImport))),
        )
        .child(
            p.button("mk-load", icons::REFRESH, "Read again")
                .tooltip("Read ~/.ssh and the inventory's IdentityFile paths again")
                .on_click(p.send(mk(MkMsg::Load))),
        )
        .child(
            div().w(px(220.)).child(
                p.field("mk-filter", &d.filter, |d, t| on_mine(d, |m| m.filter = t))
                    .placeholder("Filter"),
            ),
        )
        .when(mine.loading, |d| d.child(Spinner::new()))
        .child(
            p.note(format!("in {}", mine.dir.display()))
                .text_size(px(12.)),
        );
    let mut v = vec![bar.into_any_element()];
    let all = match &mine.keys {
        None => {
            v.push(p.note("Reading your keys…").into_any_element());
            return v;
        }
        Some(Err(e)) => {
            v.push(p.red(e.clone()).into_any_element());
            return v;
        }
        Some(Ok(all)) => all,
    };
    let keys: Vec<&LocalKey> = all
        .iter()
        .filter(|k| {
            let text = format!(
                "{} {} {} {}",
                name(k),
                k.kind,
                k.comment,
                k.fingerprint.as_deref().unwrap_or("")
            );
            telepad_app::matches_query(&text, &d.filter)
        })
        .collect();
    if keys.is_empty() {
        v.push(
            p.note(
                "No key pairs found. Generate key pair… makes one (Ed25519, OpenSSH format) in \
                 ~/.ssh.",
            )
            .into_any_element(),
        );
    }
    let shown = d
        .selected
        .as_ref()
        .and_then(|path| keys.iter().position(|k| &k.path == path));
    let side = match shown {
        Some(i) => detail(p, keys[i]),
        None => vec![p.note("Pick a key on the left.").into_any_element()],
    };
    v.push(
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(list(p, &keys, shown)),
            )
            .child(
                div()
                    .id("mk-detail")
                    .w(px(420.))
                    .flex_none()
                    .h_full()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .pl_3()
                    .border_l_1()
                    .border_color(p.cx.theme().border)
                    .children(side),
            )
            .into_any_element(),
    );
    v
}

fn list(p: &P<'_>, keys: &[&LocalKey], shown: Option<usize>) -> Table {
    let cells = keys
        .iter()
        .map(|k| {
            vec![
                name(k),
                k.kind.clone(),
                k.format.map_or("—", |f| f.label()).to_string(),
                if k.encrypted { "yes" } else { "no" }.to_string(),
                k.comment.clone(),
            ]
        })
        .collect();
    let paths: Rc<Vec<PathBuf>> = Rc::new(keys.iter().map(|k| k.path.clone()).collect());
    let first: Vec<(String, bool)> = keys
        .iter()
        .map(|k| (name(k), k.error.is_some() || k.permission_warning.is_some()))
        .collect();
    Table::new(
        p,
        "mykeys",
        "My keys",
        vec![
            Col::new("File").beside(44.),
            Col::new("Type"),
            Col::new("Format"),
            Col::new("Passphrase"),
            Col::new("Comment").grow(),
        ],
        cells,
    )
    .kind(Kind::Fill)
    .selected(move |r, _| Some(r) == shown)
    .cell(move |row, col, p| {
        let (name, warn) = first.get(row)?;
        (col == 0).then(|| {
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(icon(icons::KEY))
                .child(div().truncate().child(name.clone()))
                .when(*warn, |d| {
                    d.child(icon(icons::WARNING).text_color(rgb(pal(p.cx).amber)))
                })
                .into_any_element()
        })
    })
    .on_click(move |row, _, _| Some(mk(MkMsg::Select(paths.get(row)?.clone()))))
}

fn detail(p: &P<'_>, k: &LocalKey) -> Vec<AnyElement> {
    let or = |v: Vec<String>, none: &str| {
        if v.is_empty() {
            none.to_string()
        } else {
            v.join(", ")
        }
    };
    let mut rows = vec![
        ("Type", k.kind.clone()),
        (
            "Format",
            k.format.map_or("not a key", |f| f.label()).to_string(),
        ),
        (
            "Passphrase",
            if k.encrypted {
                "yes"
            } else {
                "no (anyone with the file can use it)"
            }
            .to_string(),
        ),
        (
            "Fingerprint",
            k.fingerprint.clone().unwrap_or_else(|| "—".into()),
        ),
        ("Comment", k.comment.clone()),
        (
            ".pub file",
            if k.has_pub_file {
                "next to it"
            } else {
                "missing"
            }
            .to_string(),
        ),
    ];
    if let Some(t) = k.modified {
        rows.push((
            "Changed",
            format!("{} UTC", telepad_core::history::format_utc(t)),
        ));
    }
    rows.push((
        "Logs in to",
        or(used_by(p.m, k), "— (no IdentityFile points here)"),
    ));
    rows.push((
        "Authorized on",
        or(authorized_on(p.m, k), "— (in the lists read so far)"),
    ));
    let has_pub = k.public_line.is_some();
    let path = || k.path.clone();
    let mut v = vec![
        div()
            .text_size(px(16.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(name(k))
            .into_any_element(),
        p.note(k.path.display().to_string())
            .text_size(px(12.))
            .into_any_element(),
        facts(
            rows.into_iter()
                .map(|(a, b)| (a.into(), b.into_any_element()))
                .collect(),
        )
        .into_any_element(),
    ];
    v.extend(
        k.permission_warning
            .as_ref()
            .map(|w| p.amber(w.clone()).into_any_element()),
    );
    v.extend(
        k.error
            .as_ref()
            .map(|e| p.red(e.clone()).into_any_element()),
    );
    v.push(
        wrap()
            .child(
                p.button("mk-copy", icons::COPY, "Copy public key")
                    .disabled(!has_pub)
                    .on_click(p.send(mk(MkMsg::CopyPublic(path())))),
            )
            .child(
                p.button("mk-folder", icons::FOLDER, "Open folder")
                    .on_click(p.send(mk(MkMsg::OpenFolder(path())))),
            )
            .child(
                p.act("mk-hosts", Act::Add, icons::PLUS, "Add to hosts…")
                    .tooltip(
                        "Add / revoke with this public key filled in (you pick the hosts and \
                         confirm there)",
                    )
                    .disabled(!has_pub)
                    .on_click(p.send(mk(MkMsg::AddToHosts(path())))),
            )
            .child(
                p.button("mk-convert", icons::EXPORT, "Convert / export…")
                    .tooltip(
                        "Write this key as PuTTY PPK, PEM, PKCS#8, PKCS#12, JWK, DER or OpenSSH \
                         (a new file)",
                    )
                    .disabled(k.format.is_none() || k.error.is_some())
                    .on_click(p.send(mk(MkMsg::AskConvert(path())))),
            )
            .into_any_element(),
    );
    v
}

/// Generate and Convert, when they are asked for.
pub fn dialogs(p: &P<'_>) -> [Option<Dialog>; 2] {
    let mine = p.d.keys.as_ref().map(|k| &k.mine);
    [
        mine.and_then(|m| m.generate.as_ref())
            .map(|g| generate(p, g)),
        mine.and_then(|m| m.convert.as_ref()).map(|c| convert(p, c)),
    ]
}

fn row(name: &'static str, e: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(div().w(px(100.)).flex_none().child(name))
        .child(div().flex_1().min_w_0().child(e))
}

fn gen_field(p: &P<'_>, id: &'static str, value: &str, set: fn(&mut GenForm, String)) -> Field {
    p.field(id, value, move |d, t| {
        on_mine(d, |m| {
            if let Some(g) = &mut m.generate {
                set(g, t);
            }
        });
    })
}

fn generate(p: &P<'_>, g: &GenForm) -> Dialog {
    let label_of = |t: GenType| match t {
        GenType::Rsa(_) => "RSA".to_string(),
        t => t.label().to_string(),
    };
    let kinds = [
        GenType::Ed25519,
        GenType::Ecdsa256,
        GenType::Ecdsa384,
        GenType::Ecdsa521,
        GenType::Rsa(g.rsa_bits),
    ]
    .into_iter()
    .map(|t| Item::check(p, label_of(t), t == g.kind, mk(MkMsg::GenKind(t))))
    .collect();
    let bits = [2048, 3072, 4096, 8192]
        .into_iter()
        .map(|b| {
            Item::edit(p, &b.to_string(), b == g.rsa_bits, move |d| {
                on_mine(d, |m| {
                    if let Some(g) = &mut m.generate {
                        g.rsa_bits = b;
                    }
                });
            })
        })
        .collect();
    Dialog::new(
        p,
        "mk-generate",
        icons::KEY,
        "Generate key pair",
        mk(MkMsg::CancelGenerate),
    )
    .width(520.)
    .child(row(
        "Type",
        wrap().child(p.choice("gen-type", &label_of(g.kind), kinds)),
    ))
    .when(matches!(g.kind, GenType::Rsa(_)), |d| {
        d.child(row(
            "Bits",
            wrap().child(p.choice("gen-bits", &g.rsa_bits.to_string(), bits)),
        ))
    })
    .child(row(
        "File",
        gen_field(p, "gen-path", &g.path, |g, t| g.path = t),
    ))
    .child(row(
        "Comment",
        gen_field(p, "gen-comment", &g.comment, |g, t| g.comment = t),
    ))
    .child(row(
        "Passphrase",
        gen_field(p, "gen-pass", g.pass.expose(), |g, t| {
            *g.pass.expose_mut() = t;
        })
        .placeholder("recommended")
        .masked(),
    ))
    .child(row(
        "Repeat",
        gen_field(p, "gen-pass2", g.pass2.expose(), |g, t| {
            *g.pass2.expose_mut() = t;
        })
        .masked(),
    ))
    .when(g.pass.is_empty(), |d| {
        d.child(p.amber("Without a passphrase anyone who gets the file can log in with it."))
    })
    .child(
        p.note(
            "Runs ssh-keygen on this computer; an existing file is never overwritten. The \
             private key is readable by your user only.",
        )
        .text_size(px(12.)),
    )
    .children(g.error.as_ref().map(|e| p.red(e.clone())))
    .child(
        wrap()
            .child(
                p.act("gen-run", Act::Add, icons::KEY, "Generate")
                    .disabled(g.busy)
                    .on_click(p.send(mk(MkMsg::Generate))),
            )
            .child(
                p.button("cancel", icons::X, "Cancel")
                    .on_click(p.send(mk(MkMsg::CancelGenerate))),
            )
            .when(g.busy, |d| d.child(Spinner::new())),
    )
}

fn on_convert(d: &mut Drafts, f: impl FnOnce(&mut ConvertForm)) {
    on_mine(d, |m| {
        if let Some(c) = &mut m.convert {
            f(c);
        }
    });
}

fn convert(p: &P<'_>, c: &ConvertForm) -> Dialog {
    let title = if c.import {
        "Import key"
    } else {
        "Convert / export key"
    };
    let pass =
        |id: &'static str, value: &str, hint: &'static str, set: fn(&mut ConvertForm, String)| {
            div().w(px(230.)).child(
                p.field(id, value, move |d, t| on_convert(d, |c| set(c, t)))
                    .placeholder(hint)
                    .masked(),
            )
        };
    let mode = |m: PassMode, text: &'static str| {
        Radio::new(text)
            .label(text)
            .checked(c.mode == m)
            .on_click(p.edit(move |d, _: &bool| on_convert(d, |c| c.mode = m)))
    };
    let alg = algorithm_of(&c.algorithm);
    let targets = Target::ALL.map(|t| {
        let why = alg.as_ref().and_then(|a| unsupported(a, t));
        let radio = Radio::new(t.label())
            .label(t.label())
            .checked(c.target == t)
            .disabled(why.is_some())
            .on_click(p.edit(move |d, _: &bool| on_convert(d, |c| c.target = t)));
        wrap()
            .child(radio)
            .children(why.map(|w| p.note(w).text_size(px(12.))))
    });
    let mut d = Dialog::new(
        p,
        "mk-convert",
        icons::EXPORT,
        title,
        mk(MkMsg::CancelConvert),
    )
    .width(560.)
    .child(
        div()
            .font_weight(FontWeight::SEMIBOLD)
            .child(c.source.display().to_string()),
    )
    .child(p.note(format!(
        "{} · {}",
        c.format.map_or("unknown format", |f| f.label()),
        if c.algorithm.is_empty() {
            "type known after the passphrase"
        } else {
            &c.algorithm
        }
    )))
    .when(c.encrypted, |d| {
        d.child(wrap().child("Passphrase of this key").child(pass(
            "conv-in",
            c.pass_in.expose(),
            "",
            |c, t| {
                *c.pass_in.expose_mut() = t;
            },
        )))
    })
    .child("Write as")
    .children(targets);
    if c.target == Target::OpenPgp {
        d = d.child(row(
            "User ID",
            p.field("conv-user", &c.user_id, |d, t| {
                on_convert(d, |c| c.user_id = t);
            })
            .placeholder("Name <mail@example.com>"),
        ));
    }
    if c.target.can_encrypt() {
        d = d.child(
            wrap()
                .child(mode(PassMode::Keep, "Same passphrase"))
                .child(mode(PassMode::New, "New passphrase"))
                .child(mode(PassMode::Remove, "No passphrase")),
        );
        if c.mode == PassMode::New {
            d = d.child(
                wrap()
                    .child(pass(
                        "conv-out",
                        c.pass_out.expose(),
                        "new passphrase",
                        |c, t| *c.pass_out.expose_mut() = t,
                    ))
                    .child(pass("conv-out2", c.pass_out2.expose(), "repeat", |c, t| {
                        *c.pass_out2.expose_mut() = t
                    })),
            );
        }
        if c.mode == PassMode::Remove || c.mode == PassMode::Keep && !c.encrypted {
            d = d.child(p.amber("The new file will have no passphrase."));
        }
    } else if !c.target.is_public() {
        d = d.child(p.amber("This format has no passphrase: the private key is written in clear."));
    }
    d.child(
        p.note(
            "A new file, chosen in the next dialog; the source is never changed. Private keys \
             are written readable by your user only.",
        )
        .text_size(px(12.)),
    )
    .children(c.error.as_ref().map(|e| p.red(e.clone())))
    .children(
        c.done
            .as_ref()
            .map(|t| label(icons::CHECK_CIRCLE, t.clone()).text_color(rgb(pal(p.cx).green))),
    )
    .child(
        wrap()
            .child(
                p.button("conv-save", icons::EXPORT, "Save as…")
                    .disabled(c.busy)
                    .on_click(p.send(mk(MkMsg::Convert))),
            )
            .child(
                p.button(
                    "cancel",
                    icons::X,
                    if c.done.is_some() { "Done" } else { "Cancel" },
                )
                .on_click(p.send(mk(MkMsg::CancelConvert))),
            )
            .when(c.busy, |d| d.child(Spinner::new())),
    )
}
