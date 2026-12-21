//! The egui window as the runtime sees it (#274).

use std::sync::Arc;

use eframe::egui;
use telepad_runtime::Window;

pub struct EguiWindow(pub egui::Context);

impl Window for EguiWindow {
    fn repaint(&self) {
        self.0.request_repaint();
    }

    fn focused(&self) -> bool {
        self.0.input(|i| i.focused)
    }

    fn copy_text(&self, text: String) {
        self.0.copy_text(text);
    }

    fn close(&self) {
        self.0.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// egui's text font, Hack (arrows, symbols), emoji, Phosphor icons.
    fn pdf_fonts(&self) -> Vec<Arc<[u8]>> {
        let defs = crate::icons::definitions();
        ["Ubuntu-Light", "Hack", "NotoEmoji-Regular", "phosphor"]
            .iter()
            .filter_map(|k| defs.font_data.get(*k))
            .map(|f| {
                let b: &[u8] = (*f.font).as_ref();
                Arc::from(b)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use telepad_core::table_export::{Format, TableData, render};

    /// A PDF export (#153) embeds the UI's fonts: text, arrows and degree
    /// signs all have a glyph. `TELEPAD_TEST_PDF_OUT` keeps the file to look at.
    #[test]
    fn pdf_export_embeds_the_ui_fonts() {
        let fonts = EguiWindow(egui::Context::default()).pdf_fonts();
        assert!(fonts.len() >= 2, "text font and Hack at least");
        let t = TableData {
            title: "Ports in use on web-01".into(),
            columns: vec![
                "Port".into(),
                "Bind".into(),
                "→ Container".into(),
                "Temp".into(),
            ],
            rows: (0..60)
                .map(|i| {
                    vec![
                        (8000 + i).to_string(),
                        format!("192.0.2.{i}"),
                        "443/tcp".into(),
                        format!("{}.5 °C", 30 + i % 40),
                    ]
                })
                .collect(),
        };
        let refs: Vec<&[u8]> = fonts.iter().map(|f| f.as_ref()).collect();
        let b = render(&t, Format::Pdf, &refs, "Telepad · test").unwrap();
        assert!(b.starts_with(b"%PDF-"));
        if let Ok(p) = std::env::var("TELEPAD_TEST_PDF_OUT") {
            std::fs::write(p, &b).unwrap();
        }
    }
}
