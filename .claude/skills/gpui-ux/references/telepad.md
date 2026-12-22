# Telepad: what the gpui-ux skill needs to know

`AGENTS.md` and `docs/DEVELOPER_GUIDE.md` ("GPUI as Telepad uses it") are the source of truth; this page
maps the skill's standards to them.

## Tokens and theme

- Colours by role from gpui-kit's theme: `cx.theme().background`, `.foreground`, `.border`, `.muted`,
  `.muted_foreground`, `.secondary`, `.popover`, `.list_hover`, `.list_active`, `.ring`, `.sidebar*`,
  `.status_bar`, `.mono_font_family`, `.is_dark`. Telepad writes its light and dark colours into it in
  `crates/telepad-gui/src/theme.rs`.
- Hex values only in `crates/telepad-gui/src/theme.rs` (app colours) and `schemes.rs` (editor schemes).
- `theme::pal(cx)` (`Palette`) names a colour by its **role**; every field is an `Ink`, which only `theme.rs`
  can make, so a hex value elsewhere does not compile into a palette colour (#301):

  | Role | Use it only for |
  |---|---|
  | `danger` | down, failed, delete / revoke, errors |
  | `warning` | flags, pending updates, caution actions |
  | `success` | up, running, done |
  | `info` | good to know: reading, newer, pending changes, nginx rows |
  | `link` / `accent` | links / the part that is switched on or has the keys |
  | `special` | Portainer and what it manages |
  | `highlight` | rare emphasis: compose, checks that need access |
  | `muted` | stopped, unknown, the same on both sides |
  | `usage_low`, `usage_high`, `usage_critical`, `progress` | fills of usage and progress bars (`usage_fill(pct)`) |
  | `temp(c)`, `severity(s)` | temperature and finding by value |
  | `title`, `title_text`, `title_idle`, `tab`, `tab_text`, `filter_row` | window and dialog titles, tabs, a table's filter row |
  | `scrim`, `fan`, `added_*`, `removed_*` | behind a dialog, the fan, lines of a comparison |

  `theme::HOVER` and `HEAD_LINE` are the same in both themes; logo colours are named constants in
  `theme::brand`. A new colour is a new field named by its role, with light and dark values; text colours go
  into the contrast test in `theme.rs`.
- Text helpers on `P`: `p.note(…)` (muted), `p.danger(…)`, `p.warning(…)`, `p.color(role, …)`, `p.mono(…)`,
  `p.weak()`, `p.link(id, …)`. Editor colours are the schemes in `schemes.rs`.
- A rounded border is `.framed(radius, t)` (`ui::Framed`), not the three calls.

## Components (use these, not new ones)

| Need | Telepad |
|---|---|
| Buttons by risk | `p.act(id, Act::Danger / Edit / Add / Caution, icon, text)`; `p.button(…)`; `tool(…)` small icon with tooltip, `quiet_tool(…)` |
| Text field | `p.field(id, &draft, |drafts, text| …)` with `.focused()`, `.lazy()`, `.on_enter()`, `.masked()`, `.rows(n)` |
| Table | `crate::table::Table` (`Table::new` / `Table::controlled`): sort, filter row, value list, pager, exports, right-click menu |
| Long or variable list | `uniform_list` (table `Kind::Fill`) or `list` with a keyed `ListState` (`docker.rs: Stacks`, `hosts.rs: Cards`) |
| Dialog | `ui::Dialog` drawn by `dialogs::all` from the model / drafts: centred, dragged by its title, `Esc` closes |
| Menu | `menu::Item` lists opened with `menu::open` |
| Fold / section | `ui::Fold`, `ui::wrap()` |
| Spinner / fan | `turn::Spinner`, `turn::Fan` |
| Icons | `icons::*` (Phosphor glyphs) and `icons::label(icon, text)`; never icons from elsewhere |

## DPI and responsive layout

- DPI: GPUI scales logical `px(…)` by the window's scale factor (the owner works on a 5K monitor at 200 %
  beside a 100 % one). Table text widths are measured with the text system at `window.rem_size()`
  (`table.rs: Grid::measure`); keep it that way. Check that `telepad.exe` declares per-monitor v2 DPI
  awareness (GPUI's Windows platform / `build.rs`) when touching the manifest.
- Inner windows: `desk.rs: fit` keeps them at least 320 × 200, inside the workspace and with the title bar
  reachable; snap layouts and Arrange (`tile_rects`, `stack_rects`) size them to the workspace.
- Tables: `crate::table` samples up to 300 rows for column widths (`fill_widths`: wanted / least widths,
  `Col::keep()` for names, `.grow()` columns take the rest, short columns fill), user-dragged widths are
  kept, cut cells show a tooltip, sideways scroll when the sum is wider. Pagers switch to continuous mode
  below `pager::NARROW` (768 px, #152). Hosts cards: as many per line as fit the measured width.
- File windows (#297): lists keep `files::LIST_MIN`, the panel shrinks first (`files::panel_height`), then
  the window scrolls.
- Errors in tables (#303): a cell shows an icon and the short `ReadErrorKind::label`, the tooltip the whole
  message; its column has a least width that fits the longest label (`hosts.rs: OS_LEAST`).

## States

- Model fields carry them: `loading`, `error`, `updated`, `busy`. Pages say *why* something is empty:
  "No host has reported yet." / "No containers on any host." / "No … matches the search." (see
  `docker.rs: page`).
- Errors from effects arrive as `Msg`s and are shown inline (red note) or in the status bar
  (`Model::message_at`); retries are a button that sends the same `Msg` again.

## Keys and focus

- Six shortcut styles (`keymap.rs`: VS Code, Sublime, JetBrains, Notepad++, Emacs, nano); the editor and
  the file windows take keys through `cx.intercept_keystrokes` only while their part has focus, no menu is
  open and no dialog asks.
- Dialogs: `Esc` answers with their `close` message, `Enter` with the main action where the dialog has one.

## Risk and confirmation (owner decisions)

- Delete / revoke / kill: `Act::Danger` (red), confirmed; the worst ones need a typed word (`add`,
  `revoke`, a table or database name, `yes` for compose down).
- Anything that changes a remote host shows the exact command, SQL or file list before it runs
  (AGENTS.md Conventions).

## Accessibility and tests

- Own interactive elements carry `.role(…)`, `.aria_label(…)` and `.test_support()` (gpui-kit's buttons
  already do); headless tests in `crates/telepad-gui/src/tests.rs` find them by label.
- Status is a dot plus text (`hosts.rs: status_dot` with "up / down"), flags are chips with words.

## Done means

- A UI change updates `docs/USER_MANUAL.md` in the same PR; screenshots come from the demo lab, never the
  real inventory.
- Behaviour has a test in `telepad-app`; the window part has a headless test where it can.
- Drawing stays cheap: pages are cached views (`desk::PageView`), time on screen via `clock::now()`,
  `TELEPAD_PERF=1` to check (#296).
