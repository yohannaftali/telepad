//! Import, paste and export of hosts.

use super::*;
use crate::state::Drafts;

/// Import, paste, export.
pub(super) fn import_export(
    m: &mut Model,
    d: &mut Drafts,
    fx: &mut Vec<Effect>,
    now: Instant,
    msg: Msg,
) {
    match msg {
        Msg::Import => fx.push(Effect::PickImportFile),
        Msg::ImportSshConfig => fx.push(Effect::ReadUserSshConfig),
        Msg::ImportOpened(Ok((path, inventory))) => {
            if inventory.hosts.is_empty() {
                say(m, now, format!("No hosts found in {}", path.display()));
            } else {
                fx.push(Effect::PreviewImport {
                    inventory: inventory.clone(),
                    mode: ImportMode::Merge,
                });
                m.import = Some(ImportDialog {
                    path,
                    inventory,
                    mode: ImportMode::Merge,
                    preview: Ok(ImportSummary::default()),
                    skipped: Vec::new(),
                });
            }
        }
        Msg::ImportOpened(Err((path, e))) => {
            say(m, now, format!("Cannot import {}: {e}", path.display()));
        }
        Msg::PasteImport => d.paste = Some(PasteImport::default()),
        Msg::PasteCancel => d.paste = None,
        Msg::PasteFromClipboard => fx.push(Effect::ReadClipboard),
        Msg::ClipboardRead(r) => match (&mut d.paste, r) {
            (Some(p), Ok(text)) => {
                if !p.text.trim().is_empty() && !p.text.ends_with('\n') {
                    p.text.push('\n');
                }
                p.text.push_str(&text);
            }
            (Some(p), Err(e)) => p.problems = vec![format!("Cannot read the clipboard: {e}")],
            (None, _) => {}
        },
        Msg::PasteApply => {
            if let Some(p) = &d.paste {
                fx.push(Effect::ReadPasted(p.text.clone()));
            }
        }
        Msg::PasteRead {
            inventory,
            problems,
        } => {
            if let Some(p) = &mut d.paste {
                if inventory.hosts.is_empty() {
                    p.problems = problems;
                    p.problems.insert(0, "No hosts found in the text".into());
                } else {
                    d.paste = None;
                    fx.push(Effect::PreviewImport {
                        inventory: inventory.clone(),
                        mode: ImportMode::Merge,
                    });
                    m.import = Some(ImportDialog {
                        path: "pasted text".into(),
                        inventory,
                        mode: ImportMode::Merge,
                        preview: Ok(ImportSummary::default()),
                        skipped: problems,
                    });
                }
            }
        }
        Msg::ImportMode(mode) => {
            if let Some(dlg) = &mut m.import
                && dlg.mode != mode
            {
                dlg.mode = mode;
                fx.push(Effect::PreviewImport {
                    inventory: dlg.inventory.clone(),
                    mode,
                });
            }
        }
        Msg::ImportPreviewed(r) => {
            if let Some(dlg) = &mut m.import {
                dlg.preview = r;
            }
        }
        Msg::ImportApply => {
            if let Some(dlg) = &m.import
                && dlg.preview.is_ok()
            {
                fx.push(Effect::ApplyImport {
                    inventory: dlg.inventory.clone(),
                    mode: dlg.mode,
                });
            }
        }
        Msg::Imported(Ok(s)) => {
            if let Some(dlg) = m.import.take() {
                say(
                    m,
                    now,
                    format!(
                        "Imported {}: {} added, {} updated, {} unchanged, {} removed",
                        dlg.path.display(),
                        s.added,
                        s.updated,
                        s.unchanged,
                        s.removed.len()
                    ),
                );
            }
            fx.push(Effect::LoadHosts);
        }
        Msg::Imported(Err(e)) => {
            if let Some(dlg) = &mut m.import {
                dlg.preview = Err(format!("Import failed, nothing changed: {e}"));
            }
        }
        Msg::ImportCancel => m.import = None,
        Msg::Export => fx.push(Effect::PickExportFile),
        Msg::Exported(r) => {
            let text = match r {
                Ok((n, path)) => format!("Exported {n} hosts to {}", path.display()),
                Err(e) => format!("Export failed: {e}"),
            };
            say(m, now, text);
        }
        other => debug_assert!(false, "not here: {other:?}"),
    }
}
