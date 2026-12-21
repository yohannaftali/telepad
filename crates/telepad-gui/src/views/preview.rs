//! Previews in the file windows (#252): the preview pane beside the two
//! panes and Quick Look (Space). The pictures, texts and lists come ready
//! from the runtime ([`telepad_core::files::preview`]); this draws them.

use std::sync::Arc;

use eframe::egui::{self, RichText, text::LayoutJob};
use telepad_app::Msg;
use telepad_app::files::{FileSession, FmMsg, Preview, PvState};
use telepad_core::db::human_size;
use telepad_core::files::preview::Shown;
use telepad_core::files::time_text;

use crate::icons::{self, label as il};
use crate::widgets::usage_color;

fn send(out: &mut Vec<Msg>, m: FmMsg) {
    out.push(Msg::Files(m));
}

/// The preview of `p`: name and facts, then the content.
pub fn body(ui: &mut egui::Ui, s: &FileSession, p: &Preview, out: &mut Vec<Msg>) {
    let id = s.id;
    let local = s.local_side(p.side);
    ui.horizontal_wrapped(|ui| {
        let icon = if p.is_dir { icons::FOLDER } else { icons::INFO };
        ui.label(RichText::new(il(icon, &p.name)).strong());
        if !p.is_dir {
            ui.label(RichText::new(human_size(p.size)).weak());
        }
        ui.label(RichText::new(time_text(p.mtime)).weak().small());
    });
    ui.horizontal_wrapped(|ui| {
        let why = (!local).then_some("Only for files on this computer: download it first");
        for (text, msg, file_only) in [
            (
                il(icons::ARROW_LINE_UP, "Open"),
                FmMsg::PreviewOpenApp(id),
                true,
            ),
            (
                il(icons::FOLDER_OPEN, "Show in folder"),
                FmMsg::PreviewReveal(id),
                false,
            ),
        ] {
            let on = why.is_none() && !(file_only && p.is_dir);
            let r = ui.add_enabled(on, egui::Button::new(text).small());
            let r = match why {
                Some(w) => r.on_disabled_hover_text(w),
                None if file_only => {
                    r.on_hover_text("With its app; programs and scripts are never opened")
                }
                None => r.on_hover_text("In the system's file manager"),
            };
            if r.clicked() {
                send(out, msg);
            }
        }
    });
    ui.separator();
    match &p.state {
        PvState::Loading => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Reading…");
            });
        }
        PvState::Failed(e) => {
            ui.colored_label(usage_color(95.0), format!("{} {e}", icons::X_CIRCLE));
        }
        PvState::NoPreview(why) => {
            ui.label(RichText::new(format!("No preview: {why}.")).weak());
        }
        PvState::TooBig(why) => {
            ui.label(RichText::new(format!("{why}.")).weak());
            if ui.button("Load anyway").clicked() {
                send(out, FmMsg::PreviewFull(id));
            }
        }
        PvState::Ready(shown) => content(ui, s, p, shown, out),
    }
}

fn content(
    ui: &mut egui::Ui,
    s: &FileSession,
    p: &Preview,
    shown: &Arc<Shown>,
    out: &mut Vec<Msg>,
) {
    let id = s.id;
    let part_note = |ui: &mut egui::Ui, out: &mut Vec<Msg>| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Only the start of the file is shown.").weak());
            if !p.full && ui.small_button("Load anyway").clicked() {
                send(out, FmMsg::PreviewFull(id));
            }
        });
    };
    match &**shown {
        Shown::Text {
            text,
            lang,
            charset,
            part,
        } => {
            ui.label(
                RichText::new(format!("{} · {charset}", lang.name()))
                    .weak()
                    .small(),
            );
            if *part {
                part_note(ui, out);
            }
            let mono = egui::TextStyle::Monospace.resolve(ui.style());
            let lang = *lang;
            let mut layouter = |ui: &egui::Ui, b: &dyn egui::TextBuffer, _w: f32| {
                let job = super::text_editor::layout(ui, b.as_str(), lang, &mono);
                ui.fonts_mut(|f| f.layout_job(job))
            };
            egui::ScrollArea::both()
                .id_salt(("files-preview-text", id, p.seq))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    // A &str: selectable and copyable, never changed.
                    let mut t: &str = text;
                    ui.add(
                        egui::TextEdit::multiline(&mut t)
                            .code_editor()
                            .desired_width(f32::INFINITY)
                            .layouter(&mut layouter),
                    );
                });
        }
        Shown::Markdown { text, part } => {
            if *part {
                part_note(ui, out);
            }
            egui::ScrollArea::vertical()
                .id_salt(("files-preview-md", id, p.seq))
                .auto_shrink([false, false])
                .show(ui, |ui| markdown(ui, text));
        }
        Shown::Image {
            width,
            height,
            rgba,
            src_width,
            src_height,
            format,
        } => {
            ui.label(
                RichText::new(format!("{src_width} × {src_height} · {format}"))
                    .weak()
                    .small(),
            );
            let key = egui::Id::unique(("files-preview-tex", id, p.seq));
            let tex = match ui.data(|d| d.get_temp::<egui::TextureHandle>(key)) {
                Some(t) => t,
                None => {
                    let img = egui::ColorImage::from_rgba_unmultiplied(
                        [*width as usize, *height as usize],
                        rgba,
                    );
                    let t = ui.ctx().load_texture(
                        format!("preview-{}", p.seq),
                        img,
                        Default::default(),
                    );
                    ui.data_mut(|d| d.insert_temp(key, t.clone()));
                    t
                }
            };
            let room = ui.available_size();
            let size = egui::vec2(*width as f32, *height as f32);
            let f = (room.x / size.x).min(room.y / size.y).clamp(0.01, 1.0);
            ui.centered_and_justified(|ui| {
                ui.add(egui::Image::new((tex.id(), size * f)));
            });
        }
        Shown::Archive { entries, more } => {
            let dirs = entries.iter().filter(|e| e.2).count();
            let total: u64 = entries.iter().map(|e| e.1).sum();
            ui.label(
                RichText::new(format!(
                    "{} files, {dirs} folders, {} unpacked{}",
                    entries.len() - dirs,
                    human_size(total),
                    if *more { " (the first ones only)" } else { "" }
                ))
                .weak(),
            );
            egui::ScrollArea::vertical()
                .id_salt(("files-preview-zip", id, p.seq))
                .auto_shrink([false, false])
                .show_rows(ui, 18.0, entries.len(), |ui, rows| {
                    for (name, size, dir) in &entries[rows] {
                        ui.horizontal(|ui| {
                            let icon = if *dir { icons::FOLDER } else { icons::INFO };
                            ui.label(RichText::new(format!("{icon} {name}")).monospace().small());
                            if !dir {
                                ui.label(RichText::new(human_size(*size)).weak().small());
                            }
                        });
                    }
                });
        }
        Shown::Folder {
            files,
            folders,
            bytes,
        } => {
            ui.label(format!("{files} file(s), {folders} folder(s)"));
            ui.label(
                RichText::new(format!(
                    "{} in the files directly in it; Properties counts the folders inside too",
                    human_size(*bytes)
                ))
                .weak(),
            );
        }
    }
}

/// Markdown as text: headings, emphasis, code, lists and quotes. Links are
/// shown with their address and never opened; pictures by their text only.
pub fn markdown(ui: &mut egui::Ui, text: &str) {
    use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};
    let body = egui::TextStyle::Body.resolve(ui.style());
    let mono = egui::TextStyle::Monospace.resolve(ui.style());
    let strong = ui.visuals().strong_text_color();
    let plain = ui.visuals().text_color();
    let link = ui.visuals().hyperlink_color;
    let weak = ui.visuals().weak_text_color();
    let mut job = LayoutJob::default();
    let (mut bold, mut italic, mut code_block) = (false, false, false);
    let mut heading: Option<HeadingLevel> = None;
    let mut links: Vec<String> = Vec::new();
    let mut lists: Vec<Option<u64>> = Vec::new();
    let mut quote = 0usize;
    let flush = |ui: &mut egui::Ui, job: &mut LayoutJob, code: bool| {
        if job.text.trim().is_empty() {
            *job = LayoutJob::default();
            return;
        }
        let j = std::mem::take(job);
        if code {
            egui::Frame::new()
                .fill(ui.visuals().extreme_bg_color)
                .inner_margin(6.0)
                .show(ui, |ui| ui.add(egui::Label::new(j)));
        } else {
            ui.add(egui::Label::new(j).wrap());
        }
        ui.add_space(4.0);
    };
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    for ev in Parser::new_ext(text, opts) {
        let format = |job: &LayoutJob| {
            let mut f = egui::TextFormat {
                font_id: body.clone(),
                color: plain,
                ..Default::default()
            };
            if let Some(h) = heading {
                let size = match h {
                    HeadingLevel::H1 => 1.6,
                    HeadingLevel::H2 => 1.35,
                    HeadingLevel::H3 => 1.2,
                    _ => 1.05,
                };
                f.font_id.size *= size;
                f.color = strong;
            }
            if bold {
                f.color = strong;
            }
            f.italics = italic;
            if !links.is_empty() {
                f.color = link;
                f.underline = egui::Stroke::new(1.0, link);
            }
            if quote > 0 {
                f.color = weak;
            }
            let _ = job;
            f
        };
        match ev {
            Event::Start(Tag::Heading { level, .. }) => heading = Some(level),
            Event::End(TagEnd::Heading(_)) => {
                flush(ui, &mut job, false);
                heading = None;
            }
            Event::Start(Tag::Strong) => bold = true,
            Event::End(TagEnd::Strong) => bold = false,
            Event::Start(Tag::Emphasis) => italic = true,
            Event::End(TagEnd::Emphasis) => italic = false,
            Event::Start(Tag::BlockQuote(_)) => quote += 1,
            Event::End(TagEnd::BlockQuote(_)) => {
                flush(ui, &mut job, false);
                quote = quote.saturating_sub(1);
            }
            Event::Start(Tag::CodeBlock(_)) => {
                flush(ui, &mut job, false);
                code_block = true;
            }
            Event::End(TagEnd::CodeBlock) => {
                flush(ui, &mut job, true);
                code_block = false;
            }
            Event::Start(Tag::List(first)) => {
                flush(ui, &mut job, false);
                lists.push(first);
            }
            Event::End(TagEnd::List(_)) => {
                flush(ui, &mut job, false);
                lists.pop();
            }
            Event::Start(Tag::Item) => {
                flush(ui, &mut job, false);
                let depth = lists.len().saturating_sub(1);
                let mark = match lists.last_mut() {
                    Some(Some(n)) => {
                        let m = format!("{n}. ");
                        *n += 1;
                        m
                    }
                    _ => "• ".to_string(),
                };
                let f = format(&job);
                job.append(&format!("{}{mark}", "    ".repeat(depth)), 0.0, f);
            }
            Event::End(TagEnd::Item | TagEnd::Paragraph | TagEnd::TableRow | TagEnd::TableHead) => {
                flush(ui, &mut job, false);
            }
            Event::Start(Tag::Link { dest_url, .. }) => links.push(dest_url.to_string()),
            Event::End(TagEnd::Link) => {
                if let Some(url) = links.pop() {
                    let f = egui::TextFormat::simple(body.clone(), weak);
                    job.append(&format!(" ({url})"), 0.0, f);
                }
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                let f = egui::TextFormat::simple(body.clone(), weak);
                job.append(&format!("[picture {dest_url}: "), 0.0, f);
            }
            Event::End(TagEnd::Image) => {
                let f = egui::TextFormat::simple(body.clone(), weak);
                job.append("]", 0.0, f);
            }
            Event::Text(t) => {
                let mut f = format(&job);
                if code_block {
                    f.font_id = mono.clone();
                }
                job.append(&t, 0.0, f);
            }
            Event::Code(t) => {
                let mut f = format(&job);
                f.font_id = mono.clone();
                f.background = ui.visuals().extreme_bg_color;
                job.append(&t, 0.0, f);
            }
            Event::SoftBreak => {
                let f = format(&job);
                job.append(" ", 0.0, f);
            }
            Event::HardBreak => {
                let f = format(&job);
                job.append("\n", 0.0, f);
            }
            Event::End(TagEnd::TableCell) => {
                let f = format(&job);
                job.append("  │  ", 0.0, f);
            }
            Event::TaskListMarker(done) => {
                let f = format(&job);
                job.append(if done { "[x] " } else { "[ ] " }, 0.0, f);
            }
            Event::Rule => {
                flush(ui, &mut job, false);
                ui.separator();
            }
            Event::Html(t) | Event::InlineHtml(t) => {
                let f = egui::TextFormat::simple(mono.clone(), weak);
                job.append(&t, 0.0, f);
            }
            _ => {}
        }
    }
    flush(ui, &mut job, code_block);
}

#[cfg(test)]
mod tests {
    use eframe::egui;

    #[test]
    fn markdown_is_drawn_without_opening_anything() {
        let ctx = egui::Context::default();
        let text = "# Title\n\nSome **bold** and *italic* and `code`.\n\n- one\n- two\n\n1. a\n2. b\n\n> quote\n\n```\nfn x() {}\n```\n\n[link](https://example.invalid) ![pic](https://example.invalid/x.png)\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n---\n<b>html</b>\n";
        let mut shown = Vec::new();
        let mut o = ctx.run_ui(egui::RawInput::default(), |ui| {
            super::markdown(ui, text);
        });
        for c in &o.shapes {
            if let egui::Shape::Text(t) = &c.shape {
                shown.push(t.galley.text().to_string());
            }
        }
        o.textures_delta.clear();
        let all = shown.join("\n");
        for want in [
            "Title",
            "• one",
            "2. b",
            "fn x() {}",
            "(https://example.invalid)",
            "[picture https://example.invalid/x.png: pic]",
            "quote",
        ] {
            assert!(all.contains(want), "{want} in {all}");
        }
        assert!(o.platform_output.commands.is_empty(), "nothing opened");
    }

    /// Every kind drawn: its texts, a picture as a texture, Load anyway.
    #[test]
    fn every_kind_of_preview_is_drawn() {
        use std::sync::Arc;
        use telepad_app::Msg;
        use telepad_app::files::{FileSession, FmMsg, Preview, PvState};
        use telepad_core::files::preview::Shown;
        let ctx = egui::Context::default();
        let s = FileSession::default();
        let mut p = Preview {
            seq: 1,
            side: telepad_app::files::Side::Local,
            name: "x".into(),
            path: "/x".into(),
            is_dir: false,
            size: 5,
            mtime: None,
            quick: false,
            full: false,
            state: PvState::Loading,
        };
        let run = |p: &Preview, click: Option<&str>| {
            let mut out: Vec<Msg> = Vec::new();
            let mut texts = Vec::new();
            let mut at = None;
            for frame in 0..3 {
                let events = match (frame, at) {
                    (2, Some(pos)) => vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: Default::default(),
                        },
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            modifiers: Default::default(),
                        },
                    ],
                    _ => vec![],
                };
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    events,
                    ..Default::default()
                };
                texts.clear();
                let mut images = 0;
                let mut o = ctx.run_ui(input, |ui| super::body(ui, &s, p, &mut out));
                for c in &o.shapes {
                    match &c.shape {
                        egui::Shape::Text(t) => {
                            let r = egui::Rect::from_min_size(t.pos, t.galley.size());
                            texts.push((t.galley.text().to_string(), r.center()));
                        }
                        egui::Shape::Mesh(m) if m.texture_id != egui::TextureId::default() => {
                            images += 1
                        }
                        egui::Shape::Rect(r) if r.brush.is_some() => images += 1,
                        _ => {}
                    }
                }
                o.textures_delta.clear();
                if let Some(c) = click {
                    at = texts.iter().find(|(t, _)| t == c).map(|(_, p)| *p);
                }
                texts.push((format!("images={images}"), egui::Pos2::ZERO));
            }
            let all: Vec<String> = texts.into_iter().map(|(t, _)| t).collect();
            (all.join("\n"), out)
        };
        p.state = PvState::Ready(Arc::new(Shown::Image {
            width: 4,
            height: 2,
            rgba: vec![200; 32],
            src_width: 4000,
            src_height: 2000,
            format: "PNG",
        }));
        let (t, _) = run(&p, None);
        assert!(
            t.contains("4000 × 2000 · PNG") && t.contains("images=1"),
            "{t}"
        );
        p.state = PvState::Ready(Arc::new(Shown::Archive {
            entries: vec![
                ("site/".into(), 0, true),
                ("site/a.html".into(), 2048, false),
            ],
            more: false,
        }));
        let (t, _) = run(&p, None);
        assert!(
            t.contains("1 files, 1 folders") && t.contains("site/a.html"),
            "{t}"
        );
        p.state = PvState::Ready(Arc::new(Shown::Folder {
            files: 3,
            folders: 2,
            bytes: 10,
        }));
        assert!(run(&p, None).0.contains("3 file(s), 2 folder(s)"));
        p.state = PvState::Ready(Arc::new(Shown::Text {
            text: "echo hi\n".into(),
            lang: telepad_core::files::syntax::Lang::Shell,
            charset: "UTF-8".into(),
            part: true,
        }));
        let (t, out) = run(&p, Some("Load anyway"));
        assert!(t.contains("echo hi") && t.contains("Shell · UTF-8"), "{t}");
        assert!(
            matches!(&out[..], [Msg::Files(FmMsg::PreviewFull(_))]),
            "{out:?}"
        );
        p.state = PvState::TooBig("40 MiB is larger than 32 MiB for a preview".into());
        let (_, out) = run(&p, Some("Load anyway"));
        assert!(matches!(&out[..], [Msg::Files(FmMsg::PreviewFull(_))]));
        // A host's file: Open and Show in folder do nothing.
        p.side = telepad_app::files::Side::Remote;
        p.state = PvState::NoPreview("PDF is not previewed yet".into());
        let (t, out) = run(&p, Some("\u{e0b8}  Open"));
        assert!(t.contains("No preview: PDF") && out.is_empty(), "{t}");
    }
}
