# telepad-gui

`crates/telepad-gui` — the desktop application. Builds the `telepad` executable: an egui
window (via eframe) that draws the [`telepad-app`](telepad-app.md) state. Its effects are run by
[`telepad-runtime`](telepad-runtime.md).

[Back to the developer guide](../DEVELOPER_GUIDE.md#crates) · other crates:
[telepad-core](telepad-core.md) · [telepad-app](telepad-app.md) ·
[telepad-runtime](telepad-runtime.md) · [telepad-check](telepad-check.md) ·
outside libraries: [DEPENDENCIES.md](../DEPENDENCIES.md)

## At a glance

| | |
|---|---|
| Kind | binary `telepad` (`src/main.rs`) |
| Depends on | `telepad-core`, `telepad-app`, `telepad-runtime`, `eframe` (egui), `egui_extras`, `pulldown-cmark`; build: `winresource` (Windows) |
| Size | ~30 000 lines |
| Tests | `cargo test -p telepad-gui` (theme contrast, glyph coverage, PDF fonts, the file window from the keyboard and mouse) |
| Run | `cargo run --release --bin telepad` |

## Rules

- **Views never do I/O.** A view reads `&Model`, may edit `&mut Drafts`, and returns `Msg`s.
  No core I/O, no `platform`, no `rfd`, no threads in `views/`.
- **Nothing here touches the outside world** (database, ssh, network, files, OS): that is the
  runtime's work.
- **Only one OS window.** Pages, inner windows and dialogs are drawn inside it.
- **Every table uses `crate::table`**, never a bare `TableBuilder` / `egui::Grid` with a header.
- **Every character in the UI has a glyph** (test `every_character_in_the_ui_has_a_glyph`).

## Files

| Path | What it does |
|---|---|
| `src/main.rs` | Arguments (`--config`, `--db`, `--prefs`, `--history`, `--update-db`, `--open-ssh <alias>`); no console window in Windows release builds (`windows_subsystem = "windows"`) |
| `src/app.rs` | `run()` opens the eframe window (title, size, icon); `TelepadApp` installs fonts, image loaders and themes; each frame: `runtime.frame()` → apply theme → `views::draw()` → `runtime.dispatch()` every returned `Msg`; `on_exit` flushes the writer threads |
| `src/window.rs` | `EguiWindow`: repaint, focus, copy, close and the PDF fonts for the runtime (`telepad_runtime::Window`, #274) |
| `src/views/` | One module per screen (`panels`, `workspace`, `overview`, `detail`, `docker`, `database` (+ `database_dump`: Export database / Run SQL file / zip chooser, #244), `files`, `text_editor`, `portainer`, `keys`, `mykeys`, `logins`, `strategy`, `host_sync`, `config` (#226), `security` (#235-#240), `certs` (#233, #234), …); `views::draw` is the entry point |
| `src/table.rs` | The shared table component: columns, sort, filter row, value dropdown, pager, right-click menu, exports |
| `src/widgets.rs` | Drawing helpers and colours: bars, status dot, action buttons by risk (`Act`), `dialog_window` (movable dialog that opens centred, #246), host right-click menu, light / dark visuals, `Palette`; sidebar rows (`nav_button`, `side_toggle`, `side_section`, #224); tabs (`tab`, `tab_bar`, `Palette::tab`, #225: every tab bar uses them) |
| `src/editor_theme.rs` | Editor colour schemes (`SCHEMES`) |
| `src/keymap.rs` | Editor keyboard shortcut profiles (#205): commands, the six profiles, the matcher that takes their keys out of a frame's input before the text field sees them |
| `src/icons.rs` | Phosphor icon font, font setup (`install`, `definitions`), OS logo detection |
| `assets/` | Fonts (`Phosphor.ttf`), OS logos (SVG), app icon (`.png`, `.ico`, `.icns`) |
| `build.rs` | Windows only: embeds `telepad.ico` and version info into `telepad.exe` with `winresource` |

## Runtime

Lives in its own crate since #274: [telepad-runtime](telepad-runtime.md). `src/window.rs`
(`EguiWindow`) is what it knows of egui.

## Views

`views::draw(ui, &Model, &mut Drafts, now) -> Vec<Msg>` draws the top bar, the page sidebar,
the inner windows of the `Workspace` and any dialog. Each view module has the same shape:

```rust
pub fn show(ui: &mut egui::Ui, model: &Model, drafts: &mut Drafts, out: &mut Vec<Msg>) {
    ui.text_edit_singleline(&mut drafts.filter);          // drafts: edit in place
    if ui.button("Refresh").clicked() {
        out.push(Msg::Refresh);                           // intent: a Msg, never I/O
    }
}
```

The [developer guide](../DEVELOPER_GUIDE.md#egui-as-telepad-uses-it) explains how egui is used
(immediate mode, ids, inner windows, the table component, the editor).

## Tests

GUI tests check facts that matter without opening a window: contrast of every theme and
editor scheme, that every character used in UI text has a glyph, that the PDF export finds its
fonts. Behaviour is tested in [`telepad-app`](telepad-app.md), not here.
