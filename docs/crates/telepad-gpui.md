# telepad-gpui

`crates/telepad-gpui` — a **trial** of Telepad's window with [GPUI](https://gpui.rs/) through
[gpui-kit](https://github.com/longbridge/gpui-kit) (#275): the shell and the Hosts page on the real
model and runtime. It is not in any released package. Results: [study](../studies/gpui.md).

[Back to the developer guide](../DEVELOPER_GUIDE.md#crates) · the window users have:
[telepad-gui](telepad-gui.md)

## Run

```
cd crates/telepad-gpui
cargo run --release                 # same --config, --db, --prefs, --history, --update-db as telepad
cargo run --release -- --speed      # scrolls 100 000 rows for 5 s and shows the time between frames
cargo test
```

It is **not a member of Telepad's workspace** and has its own `Cargo.lock`: gpui 0.3 needs exactly
`unicode-properties` 0.1.3 and egui 0.37 needs 0.1.4 or newer, so one lock file cannot hold both.
`cargo run -p telepad-gpui` from the top folder therefore does not work.

It opens the same `telepad.db` as Telepad: do not run both on one database, give the trial a copy.

## Files

| Path | What it does |
|---|---|
| `src/main.rs` | Arguments, the X11 fallback, opens the window |
| `src/core.rs` | `Core`: `State` + `Runtime`. `send(Msg)` is the only way into `update()`; it notifies the views. `GpuiWindow` is the `telepad_runtime::Window` (its calls come from any thread and go through a channel) |
| `src/shell.rs` | Top bar, sidebar, status bar, settings menu, what a page shows (`content`); asks before closing |
| `src/desk.rs` | `Desk`, the workspace: inner windows with tabs, move / resize (`Drag`), snap layouts, the strip of minimized windows; geometry is in pure functions with tests |
| `src/picker.rs` | Searchable dropdowns: workspaces, open windows |
| `src/pages.rs` | Title, icon, closing message and first size of every page |
| `src/dialogs.rs` | Dialogs drawn while the model asks for them |
| `src/ui.rs` | What pages build with: `P` (model, drafts, `send`, `edit`), `Field` (a text field bound to a draft), `Act` buttons by risk, `Dialog`, `tool`, `Part` |
| `src/table.rs` | The table every page uses: `Table::new` (cells as text, state in `Drafts::tables`) and `Table::controlled`; filter row, value list, fitted widths, pager, row drag, exports |
| `src/menu.rs` | Right-click menus as a list of `Item`s with submenus; the window shows one (`Core::menu`) |
| `src/hosts.rs` | Hosts page: table and cards, cells, a host's right-click menu |
| `src/host.rs` | Host page and My Computer: buttons, system, maintenance, usage, disks, network, sensors, graphics, ports, applications |
| `src/host_editor.rs` | Dialogs: add / edit a host with Remote Desktop settings, import, paste, how a container runs |
| `src/sets.rs` | Groups, Clusters, Hosts - [name] and their dialogs |
| `src/security.rs`, `src/certs.rs` | Security and Certificates pages, and their sections of a host page |
| `src/keys.rs`, `src/mykeys.rs` | Authorized keys page: by server, by key, Add / revoke with its typed word, all accounts, My keys with Generate and Convert |
| `src/host_sync.rs`, `src/logins.rs`, `src/strategy.rs`, `src/config.rs` | Host Management, Log info with security events, Update Strategy, Config |
| `src/text_editor.rs` | The editor (`Ed`, one per editor window, kept while the window is hidden): tabs, find bar, status bar, compare, its dialogs. `view(p, Kind, editable)` puts the same editor in any page; a new kind of text = a new `Kind` |
| `src/keymap.rs`, `src/schemes.rs` | The six shortcut styles (`press` looks a key up before the text sees it) and the colour schemes |
| `src/files.rs` | File windows: one `Fm` per window (focus of the two lists, prepared lists, pictures, sizes of its parts), keys, dragging, navigation, details and icons, row and View menus |
| `src/file_list.rs` | What a pane shows, prepared once until something changes: rows, groups, icons of file kinds, lines of the icons view (no drawing) |
| `src/files_panel.rs`, `src/files_dialogs.rs`, `src/preview.rs` | The panel below (transfers, history, shelf, search, disk use), every dialog of a file window, previews and Quick Look (Markdown as text, nothing loaded from outside) |
| `src/database.rs` | Database windows: login, tree, the five tabs, data grid with editing, queries (in the text editor, `Kind::Query`), SQL log |
| `src/database_structure.rs`, `src/database_dialogs.rs` | The structure editor; every dialog (exact SQL before anything runs, export, import, dumps, SQL files) |
| `src/portainer.rs` | Portainers, Portainer - [name], Stack page (containers, compose file, review), Variables, and their dialogs |
| `src/docker.rs`, `src/cluster.rs` | Docker / Podman, Kubernetes and Docker Swarm pages, and their sections of a host page |
| `src/theme.rs` | Telepad's light and dark colours as gpui-kit's theme |
| `src/icons.rs`, `src/assets.rs` | Phosphor glyphs, system logos (files of `telepad-gui/assets`) |
| `src/speed.rs` | The 100 000 row page |
| `src/tests.rs` | Headless window tests (`#[gpui_kit::test]`): sort, sidebar, delete question, theme, right-click menu |

## Rules

- A page is a function `fn(&P) -> element`: it reads `p.m` / `p.d`, answers with `p.send(Msg)` or
  `p.edit(|drafts, value| …)`. Text fields are `p.field(id, &draft.text, |drafts, text| …)`; the
  draft is the truth, the field follows it.
- Drags and other passing state live in the entity that draws them, never in the model.
- Views read the model and call `Core::send`; no I/O, no `update()` elsewhere.
- Never read `Core` inside `Core::update` (GPUI stops the program): the table reads it while drawing,
  so it is filled from the shell's observer, not from `send`.
- `platform::x11_when_wayland_has_no_vulkan` (core) runs first in `main`: GPUI opens no Wayland window
  with software OpenGL alone.
- CI: `.github/workflows/gpui.yml` tests, builds and starts it on the five release targets
  (`scripts/try-gpui.py`; pictures and logs are kept as artifacts).
