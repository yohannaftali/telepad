# telepad-gui

`crates/telepad-gui` — the desktop application. Builds the `telepad` executable: a
[GPUI](https://gpui.rs/) window (through gpui-kit) that draws the [`telepad-app`](telepad-app.md) state. Its effects are run by
[`telepad-runtime`](telepad-runtime.md).

[Back to the developer guide](../DEVELOPER_GUIDE.md#crates) · other crates:
[telepad-core](telepad-core.md) · [telepad-app](telepad-app.md) ·
[telepad-runtime](telepad-runtime.md) · [telepad-check](telepad-check.md) ·
outside libraries: [DEPENDENCIES.md](../DEPENDENCIES.md)

## At a glance

| | |
|---|---|
| Kind | binary `telepad` (`src/main.rs`) |
| Depends on | `telepad-core`, `telepad-app`, `telepad-runtime`, `gpui-kit`, `async-channel`, `image`, `pulldown-cmark`; build: `winresource` (Windows) |
| Tests | `cargo test -p telepad-gui` (the window without a screen: clicks, keys, dragging; contrast; PDF fonts) |
| Run | `cargo run --release --bin telepad` |

## Files

| Path | What it does |
|---|---|
| `src/main.rs` | Arguments (`--config`, `--db`, `--prefs`, `--history`, `--update-db`, `--open-ssh <alias>`), the X11 fallback, opens the window; no console window in Windows release builds |
| `src/core.rs` | `Core`: `State` + `Runtime`. `send(Msg)` is the only way into `update()`; it notifies the views. `GpuiWindow` is the `telepad_runtime::Window` (its calls come from any thread and go through a channel) |
| `src/shell.rs` | Top bar, sidebar, status bar, settings menu, what a page shows (`content`); asks before closing |
| `src/desk.rs` | `Desk`, the workspace: inner windows with tabs, move / resize (`Drag`), snap layouts, the strip of minimized windows; geometry is in pure functions with tests. `PageView`: each window's page as a cached view (#296); the focused one is built at once after a change, the others after a pause (`LATER`, `LATEST`) |
| `src/clock.rs` | The time pages show: `now()` / `since(t)`; a page that read it is built again every second (`Watch`), others only when the model changes; `short`: how every age is written |
| `src/perf.rs` | `TELEPAD_PERF=1`: frames, their time and the pages built, once a second on stderr; counts for `tests_perf.rs` |
| `src/picker.rs` | Searchable dropdowns: workspaces, open windows |
| `src/pages.rs` | Title, icon, closing message and first size of every page |
| `src/dialogs.rs` | Dialogs drawn while the model asks for them |
| `src/ui.rs` | What pages build with: `P` (model, drafts, `send`, `edit`), `Field` (a text field bound to a draft), `Act` buttons by risk, `Dialog`, `tool`, `Part`, `Framed` (rounded border), `lines` (a long page as a virtual list) |
| `src/table.rs` | The table every page uses: `Table::new` (cells as text, state in `Drafts::tables`) and `Table::controlled`; filter row, value list, fitted widths, pager, row drag, exports |
| `src/turn.rs` | `Spinner` and `Fan`: svgs turned by the window in the painted scene (`with_timed_transformation`), no view built again; 8 steps a second where the processor draws |
| `src/menu.rs` | Right-click menus as a list of `Item`s with submenus; the window shows one (`Core::menu`) |
| `src/hosts.rs` | Hosts page: table and cards (a `list` of lines of cards, only those on screen built), cells, a host's right-click menu |
| `src/host.rs` | Host page and My Computer: buttons, system, maintenance, usage, disks, network, sensors, graphics, ports, applications |
| `src/host_editor.rs` | Dialogs: add / edit a host with Remote Desktop settings, import, paste, how a container runs |
| `src/sets.rs` | Groups, Clusters, Hosts - [name] and their dialogs |
| `src/security.rs`, `src/certs.rs` | Security and Certificates pages, and their sections of a host page |
| `src/keys.rs`, `src/mykeys.rs` | Authorized keys page: by server, by key, Add / revoke with its typed word, all accounts, My keys with Generate and Convert |
| `src/host_sync.rs`, `src/logins.rs`, `src/strategy.rs`, `src/config.rs` | Host Management, Log info with security events, Update Strategy, Config |
| `src/text_editor.rs` | The editor (`Ed`, one per editor window, kept while the window is hidden): tabs, find bar, status bar, compare, Code / Preview / Side by side of Markdown (#327), its dialogs. `view(p, Kind, editable)` puts the same editor in any page; a new kind of text = a new `Kind` |
| `src/keymap.rs`, `src/schemes.rs` | The six shortcut styles (`press` looks a key up before the text sees it) and the colour schemes |
| `src/files.rs` | File windows: one `Fm` per window (focus of the two lists, prepared lists, pictures, sizes of its parts), keys, dragging, navigation, details and icons, row and View menus |
| `src/file_list.rs` | What a pane shows, prepared once until something changes: rows, groups, icons of file kinds, lines of the icons view (no drawing) |
| `src/markup.rs` | Draws a formatted text (#327): the blocks of `telepad-domain`'s `files/markup.rs`, only those on screen; `Paper` keeps its own scroll position (previews), `sheet` draws with a kept list (editor) |
| `src/formula.rs` | Pictures of formulas (#328): the global `Formulas`, filled by background threads; `of` answers what is drawn so far and asks for the rest |
| `src/files_panel.rs`, `src/files_dialogs.rs`, `src/preview.rs` | The panel below (transfers, history, shelf, search, disk use), every dialog of a file window, previews and Quick Look (Markdown as text, nothing loaded from outside) |
| `src/database.rs` | Database windows: login, tree, the five tabs, data grid with editing, queries (in the text editor, `Kind::Query`), SQL log |
| `src/database_structure.rs`, `src/database_dialogs.rs` | The structure editor; every dialog (exact SQL before anything runs, export, import, dumps, SQL files) |
| `src/portainer.rs` | Portainers, Portainer - [name], Stack page (containers, compose file, review), Variables, and their dialogs |
| `src/docker.rs`, `src/cluster.rs` | Docker / Podman, Kubernetes and Docker Swarm pages, and their sections of a host page |
| `src/theme.rs` | Telepad's light and dark colours as gpui-kit's theme; `Palette`: colours by role as `Ink`s, which only this file makes; `brand`: colours of system logos |
| `src/icons.rs`, `src/assets.rs` | Phosphor glyphs (also as SVG for menus), system logos |
| `src/tests.rs` | Headless window tests (`#[gpui_kit::test]`): the real pages clicked, typed into and dragged |
| `src/tests_perf.rs` | What a change builds again, and (ignored, `--release`) how long a redraw takes with 60 hosts |
| `assets/` | Fonts (Phosphor icons, Hack, Ubuntu for PDF exports), system logos, app icon (`.png`, `.ico`, `.icns`) |
| `build.rs` | Windows only: embeds `telepad.ico` and version info into `telepad.exe` with `winresource` |

## Rules

- **Pages never do I/O.** A page is a function `fn(&P) -> element`: it reads `p.m` / `p.d`, answers
  with `p.send(Msg)` or `p.edit(|drafts, value| …)`. No core I/O, no `platform`, no `rfd`, no threads.
- Text fields are `p.field(id, &draft.text, |drafts, text| …)`; the draft is the truth, the field
  follows it.
- **Every table uses `crate::table`.**
- **Only one OS window.** Pages, inner windows and dialogs are drawn inside it.
- Drags and other passing state live in the entity that draws them, never in the model.
- **Draw little (#296).** Time shown on a page comes from `clock::now()` / `clock::since`; things
  that turn use `turn` (never a timer that notifies); long pages build only their visible lines
  (`uniform_list` / `list`). `TELEPAD_PERF=1` shows what a frame costs.
- Never read `Core` inside `Core::update` (GPUI stops the program): the pickers' lists read it while
  drawing, so they are filled from the shell's observer, not from `send`.
- `platform::opengl_without_a_graphics_driver` (core) runs first in `main`, before any thread: Linux
  without hardware Vulkan draws through X11 with OpenGL (`main.rs: better_with_opengl` asks for the devices).
- CI starts the window on Windows, macOS and Linux (`scripts/try-window.sh`; pictures and logs are
  kept as artifacts).

The [developer guide](../DEVELOPER_GUIDE.md#gpui-as-telepad-uses-it) explains how GPUI is used, the
inner windows, the table component and the editor.
