# Study: GPUI as Telepad's user interface

2026-12-21. Question: can Telepad's window be built with [GPUI](https://gpui.rs/) instead of egui, what
would it cost, and in which order?

## Answer

**It can be done, and Telepad is built for it**: a prototype ran `telepad-app`'s model and `update()`
unchanged behind a GPUI window. But it means writing the whole `telepad-gui` view layer again (about
30 000 of its 35 000 lines), and **speed is not a reason**: Telepad already draws 100 000 files at about
1 ms a frame. The reasons for it are a more modern look, native text, ready-made components (data
table, code editor with diff, dock, dialogs) and a framework used by large commercial applications.

Recommended: start with two small steps that are useful or cheap by themselves, then decide with
facts (the gate below) before the large part begins.

## Owner decisions (2026-12-21)

1. The trial has to show everything: look, components and speed.
2. New window features wait, and so do releases, until the whole window has moved to GPUI.
3. Telepad must run on Linux without a graphics driver, for example in a virtual machine. This is tried
   first; if it cannot be done, it stops the migration.

## What GPUI is today

| | |
|---|---|
| GPUI | 0.3.0 (2026-12-09), the first release from its own repository; Apache-2.0; made by Zed, used by Zed and Delta |
| Stability | before 1.0: "releases can include breaking API changes"; follows the latest stable Rust |
| Drawing | Direct3D 11 (Windows), Metal (macOS), wgpu: Vulkan / OpenGL (Linux) |
| [gpui-kit](https://github.com/longbridge/gpui-kit) | 1.1.0 (2026-12-21); Apache-2.0; components on top of GPUI by Longbridge; 1.0 on 2026-12-14 promises a stable API of its own in 1.x; pins GPUI exactly (`=0.3.0`) |

GPUI alone has no buttons or text fields; gpui-kit supplies them. Telepad would depend on gpui-kit
only. Two suppliers are involved: Zed decides when GPUI changes, Longbridge when gpui-kit follows.

## Measured

A throwaway program (sidebar, a movable inner window, a table of 100 000 rows, Telepad's own `State`
and `update()`), release build on the Windows 11 development PC:

| | Prototype (gpui-kit) | Telepad 0.10.0 (egui), no hosts |
|---|---|---|
| Program size | 27.0 MB (with Telepad's core and app crates, almost no views) | 39.2 MB, everything |
| Memory (private) | 121 MB | 108 MB |
| CPU when idle | 0.06-0.09 s in 5 s | 0.00 s in 5 s |
| Scrolling 100 000 rows | 60 frames a second (the screen's rate) | about 1 ms a frame (headless measurement) |
| Crates to build | 715 | 524 |
| First release build | 3 min 36 s | not measured |

Also seen: UI Automation finds and presses its buttons, so today's way of testing the window still
works; no copyleft licence other than one MPL-2.0 crate.

## Telepad's side

| Part | Lines | With GPUI |
|---|---|---|
| `telepad-core`, `telepad-app`, `telepad-check` | 91 400 | unchanged; none of them uses egui |
| `runtime.rs` | 4 600 | its own crate `telepad-runtime` since #274; it needs five things of a window: repaint, is it in front, copy text, close, the fonts of PDF exports |
| Views, widgets, table, keymap, themes | 30 400 | written again |
| GUI tests | 55 (6 of the runtime) | the headless egui tests are written again with GPUI's test support |

egui draws everything every frame from the model; GPUI keeps views and draws again on
`cx.notify()`. With Telepad's design this is one place: after `update()`, notify.

| Telepad has | gpui-kit has | Gap |
|---|---|---|
| Table component (#153): filter row, value dropdown, pager, export, drag rows | `DataTable`: virtual rows, sort, resize, move, fit and pin columns, menus | filter row, value dropdown, pager, row drag |
| WinBox-style inner windows, snap layouts, named workspaces (#77, #94, #168) | `Dock`: tabs, splits, saved layouts; no free-floating inner windows | all of it (the prototype has a simple movable one) |
| Editor (#64): encodings, line ends, 6 key profiles, colour schemes, Diff | `Editor` (tree-sitter or syntect), diff view | key profiles, scheme mapping; encodings are in core already |
| Icons (Phosphor), light / dark palettes | own icons and themes | carry over |

## Risks

1. **Linux without a graphics driver**: GPUI looks for a hardware adapter; software drivers (virtual
   machines, some remote desktops) must be tried. Windows can fall back to a software adapter, also to
   be tried over Remote Desktop. Telepad's users are administrators, so both cases are normal.
2. **Linux in general**: many of GPUI's open issues are about Linux (keyboard layouts, Wayland,
   flicker).
3. **Two user interfaces for a while**: every new page or button has to be made twice, or new
   window features wait until the change is complete.
4. **Upgrades**: GPUI before 1.0 may break code; gpui-kit announces it in minor releases.
5. **Building**: a Windows release needs `fxc.exe` of the Windows SDK, macOS needs Xcode's Metal tools
   or the ready-made shaders, Linux more development packages.

## Order

1. **Runtime without egui** (useful in any case): `runtime.rs` moves to its own crate `telepad-runtime`
   behind a small interface (repaint, focused, copy, close).
2. **Trial window** `telepad-gpui`, a second program, not released: shell, theme, sidebar, status bar and
   the Hosts page on the real runtime.
3. **Gate**: the owner decides with the trial at hand. Go only if it starts and draws on Windows (also
   over Remote Desktop and in a virtual machine without a GPU), macOS and Ubuntu 22.04 / 24.04 (also
   without a GPU), CI builds all five packages, and the look is wanted.
4. Inner windows and workspaces; the table component.
5. Pages: Monitor, Containers, Tools and settings; then Files, Databases, Editor.
6. The new window becomes `telepad`, egui goes, documents and screenshots follow.

Steps 4 to 6 get their issues after a "go".

## Sources

- <https://gpui.rs/>, <https://github.com/zed-industries/gpui> (README, Windows and Linux pages, open issues)
- <https://zed.dev/blog/gpui-own-repository>
- <https://github.com/longbridge/gpui-kit> (README, 1.0.0 release notes, DataTable and Dock documentation)
