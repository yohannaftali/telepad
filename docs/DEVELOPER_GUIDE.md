# Telepad developer guide

How Telepad is built, for developers who want to change it. It explains the parts that are
not plain GPUI or plain Rust: the Model–View–Update core, the single-window workspace, the
table component (sort, filter row, searchable value list, paging, exports), the text editor,
and how Telepad authorizes against hosts, databases and the Portainer API.

[`AGENTS.md`](../AGENTS.md) is the map (every module and its role, the conventions, the
read-only rule and its exceptions); this guide is the walk-through. Build, test and release
steps are in [`CONTRIBUTING.md`](../CONTRIBUTING.md). Each crate has its own page in
[`docs/crates/`](crates/), and every outside library is explained in
[`DEPENDENCIES.md`](DEPENDENCIES.md). Paths below are relative to the
repository root; names are the real ones in the code.

**Contents:** [Crates](#crates) · [Model–View–Update](#modelviewupdate) ·
[Adding a feature, end to end](#adding-a-feature-end-to-end) · [GPUI as Telepad uses it](#gpui-as-telepad-uses-it) ·
[Inner windows and workspaces](#inner-windows-and-workspaces) · [The table component](#the-table-component) ·
[The searchable value list](#the-searchable-value-list) · [Paging and continuous mode](#paging-and-continuous-mode) ·
[The text editor](#the-text-editor) · [Authorization and outside services](#authorization-and-outside-services) ·
[The Portainer API](#the-portainer-api) · [Persistence](#persistence) · [Testing](#testing)

## Crates

```
telepad-gui ──► telepad-runtime ──► telepad-app ──► telepad-domain
     │                 │                                  ▲
     └─────────────────┴──► telepad-core ─────────────────┤
                                 ▲                        │
                           telepad-check ─────────────────┘
```

The workspace (`Cargo.toml`, `[workspace] members`) has six crates. Arrows are the only
allowed dependencies (a crate may also use those further along). Each crate has its own page with its modules, rules, how the others use
it and how to extend it:

| Crate | Builds | What lives there | Rules | Details |
|---|---|---|---|---|
| `telepad-domain` | library | hosts, reports and settings as values, the rules about them, the parsers of what a host printed | no I/O, no JSON / TOML, no clock; only libraries that compute | [docs/crates/telepad-domain.md](crates/telepad-domain.md) |
| `telepad-core` | library | everything that touches the outside world: ssh and the collection script, SQLite stores, the database client, SFTP, the Portainer client, key formats, `platform.rs` | no GUI; OS-specific code only in `platform.rs` | [docs/crates/telepad-core.md](crates/telepad-core.md) |
| `telepad-app` | library | the state and all behaviour: `State { model, drafts }`, `Msg`, `Effect`, `update()` | uses `telepad-domain` only; no GUI, no I/O, no outside libraries, time is a parameter | [docs/crates/telepad-app.md](crates/telepad-app.md) |
| `telepad-runtime` | library | the runtime: executes effects, for any window (`trait Window`) | no GUI toolkit; changes no state | [docs/crates/telepad-runtime.md](crates/telepad-runtime.md) |
| `telepad-gui` | `telepad` | the GPUI window: pages, inner windows, the table component, the editor | views never do I/O | [docs/crates/telepad-gui.md](crates/telepad-gui.md) |
| `telepad-check` | `telepad-check` | a headless CLI over `telepad-core`: collect once as text / JSON, update check, Log info, My Computer, Portainers | read-only | [docs/crates/telepad-check.md](crates/telepad-check.md) |

`cargo build` builds the two binaries (`default-members` = `telepad-gui`, `telepad-check`);
`cargo test --workspace` tests all six.

The rule that keeps this manageable: **all behaviour is in `telepad-app` and testable without
a window, a network or a disk**; `telepad-runtime` runs effects, `telepad-gui` only draws.

**Outside libraries** — gpui-kit, arboard, rfd, regex, rusqlite, rustls,
keyring, the database drivers, the export and key-format crates — are each described in
[DEPENDENCIES.md](DEPENDENCIES.md): what it is, which crate and modules use it, when it runs,
why Telepad uses it and how (features, API, rules). GUI libraries stay in `telepad-gui`, file
dialogs and the clipboard in `telepad-runtime`, `telepad-app` has none, `telepad-domain` only those that compute (regex, sha2, encoding_rs, …), and everything else is in `telepad-core`. A PR that adds a library
adds its entry there.

## Model–View–Update

```mermaid
flowchart LR
    view["pages: fn(&P) → element<br/>(telepad-gui, after a change)"] -- "Core::send(Msg)" --> rt["Runtime::dispatch"]
    rt -- "Msg" --> up["update(&mut State, Msg, now)<br/>(telepad-app)"]
    up -- "Vec&lt;Effect&gt;" --> rt
    rt -- "quick effect: Msg at once" --> up
    rt -- "slow effect: thread" --> thr["background job<br/>(ssh, http, SQL, files)"]
    thr -- "Msg over a channel" --> frame["Runtime::frame drains it"] --> up
```

- **`Model`** (`crates/telepad-app/src/state.rs`) is what the app knows: hosts and their
  reports, sessions (file windows, databases, Portainer pages), the workspace. Only
  `update()` changes it.
- **`Drafts`** is what the user is typing or toggling and has not committed: form fields,
  filter boxes, table sort / filter / page (`Drafts::tables`), the editor texts. Views may
  edit drafts directly; anything that must be saved, sent or checked goes through a `Msg`.
- **`Msg`** (`msg.rs`) is an intent ("user clicked Save") or a result ("hosts loaded").
- **`Effect`** is work for the outside world ("save these view settings", "read this
  Portainer"). `update()` returns them; it never performs them.
- **The runtime** (`crates/telepad-runtime`, #274; one module per area) executes effects. Quick ones return
  the next `Msg` at once (`Runtime::run` → `Option<Msg>`); slow ones go to
  `Runtime::background`, a thread that sends its `Msg` back over a channel and asks the
  window to repaint (`Window::repaint`). `Runtime::frame` drains the channel at the start of every frame. The UI thread
  never waits on ssh, the network or a native file dialog (`Runtime::pick`, see
  [File dialogs](crates/telepad-runtime.md#file-dialogs)).

The loop itself is short (`crates/telepad-gui/src/app.rs` and `telepad-runtime`):

```rust
// app.rs, every frame
self.runtime.frame(&mut self.state);              // results of background jobs → update()
let State { model, drafts } = &mut self.state;
let msgs = views::draw(root, model, drafts, Instant::now());
for msg in msgs {
    self.runtime.dispatch(&mut self.state, msg);
}

// telepad-runtime
pub fn dispatch(&mut self, state: &mut State, msg: Msg) {
    let mut queue = VecDeque::from([msg]);
    while let Some(msg) = queue.pop_front() {
        for effect in telepad_app::update(state, msg, Instant::now()) {
            if let Some(next) = self.run(effect) {
                queue.push_back(next);
            }
        }
    }
}
```

Big features keep their own sub-message types so `msg.rs` stays readable: `FmMsg` (file
windows), `EdMsg` (editor), `DbMsg` (databases), `PtMsg` / `PtEffect` (Portainers),
`StMsg` (groups and clusters), `WsMsg` (workspace), `TableMsg` (table exports). Each has
its own `update` in its module (`files.rs`, `editor.rs`, `db.rs`, `portainer.rs`, …; the arms are in groups, one file each, listed
in [telepad-app](crates/telepad-app.md)),
called from the main `update()`.

## Adding a feature, end to end

The checklist in `AGENTS.md` is: add the `Msg` (and `Effect` if it needs the outside world)
→ handle it in `update()` with a test → run the effect in `telepad-runtime` → draw or emit it in
a view. Here is a real, small one: the editor colour scheme setting (#183).

**1. State.** The choice is a view setting, saved with the others, so it is a draft and part
of `UiPrefs` (`crates/telepad-domain/src/store.rs`, saved as `settings` key `ui_editor_scheme`):

```rust
// telepad-domain/src/store.rs
pub struct UiPrefs {
    // …
    /// Editor colour scheme (#183) by its key; empty = follow the app theme.
    pub editor_scheme: String,
}
// ui_prefs() reads it:   editor_scheme: self.setting("ui_editor_scheme")?.unwrap_or_default(),
// set_ui_prefs() writes: ("ui_editor_scheme", p.editor_scheme.as_str()),

// telepad-app/src/state.rs
pub struct Drafts {
    // …
    pub editor_scheme: String,
}
```

**2. Message and update.** One message; it saves only when something changed:

```rust
// telepad-app/src/msg.rs
/// Editor colour scheme (#183) by key; empty = follow the app theme.
SetEditorScheme(String),

// telepad-app/src/update.rs
Msg::SetEditorScheme(key) => {
    if d.editor_scheme != key {
        d.editor_scheme = key;
        fx.push(Effect::SaveUiPrefs(d.ui_prefs(m)));
    }
}
```

**3. Test** (`crates/telepad-app/src/tests.rs`) — behaviour, not pixels:

```rust
let fx = update(&mut s, Msg::SetEditorScheme("monokai".into()), t0);
assert!(matches!(&fx[..], [Effect::SaveUiPrefs(p)] if p.editor_scheme == "monokai"));
assert!(update(&mut s, Msg::SetEditorScheme("monokai".into()), t0).is_empty());
```

**4. Runtime.** `Effect::SaveUiPrefs` already existed (it writes `UiPrefs` through
`Store::set_ui_prefs`), so nothing new was needed. A new effect gets a match arm in
`Runtime::run`, on a thread through `self.background(|e| …, move || …)` (the answer if it panics, the job) when it can be slow.

**5. View.** The menu's items send the message; drawing reads the choice from the drafts:

```rust
// telepad-gui/src/text_editor.rs
let item = |key: &str, name: &str| {
    Item::check(p, name, cur == key, Msg::SetEditorScheme(key.to_string()))
};
```

Then the docs: `docs/USER_MANUAL.md` for the user, `AGENTS.md` for the module map,
`CHANGE_HISTORY.md` for the record.

## GPUI as Telepad uses it

The window is made with [GPUI](https://gpui.rs/) through gpui-kit (#273). GPUI keeps **entities**
(state with an owner) and calls `render` of the ones that changed; `render` returns elements.
Telepad uses few entities and keeps the pages plain functions.

- **`Core`** (`core.rs`) is the one entity that owns `State` and the `Runtime`. `Core::send(msg, cx)`
  is the only way into `update()`; it notifies, and whoever observes `Core` draws again. Results of
  background work arrive through a channel and `Runtime::frame`. **Never read `Core` inside
  `Core::update`**: GPUI ends the program for that.
- **A page** is `fn page(p: &P<'_>) -> AnyElement`. `P` (`ui.rs`) has the model `p.m`, the drafts
  `p.d` and the ways to answer: `p.send(Msg)` and `p.edit(|drafts, value| …)` give handlers for
  `on_click`; `p.sends(Msg)` gives a function to call from anywhere.
- **Text fields** are `p.field(id, &draft.text, |drafts, text| …)`: the draft is the truth, the field
  follows it. `.focused()`, `.selected()`, `.masked()`, `.mono()`, `.rows(n)`, `.read_only(on)`,
  `.lazy()` (numbers: what is typed counts on Enter or when the field is left), `.on_enter(…)`,
  `.on_commit(…)`. A field keeps how it was made: two looks of one field are two ids.
- **Views with a memory of their own** — what only the window knows: focus, cursor, scroll position,
  prepared lists, sizes of parts — are entities: `Ed` (editor), `Fm` (file window), `Browser`
  (database window). They are kept in a global map, not in the inner window, so a minimized one
  forgets nothing; they observe `Core` and leave the map when their session is gone.
- **Ids.** An element that keeps state between frames (fields, tables, scroll areas) needs an id
  that stays the same, built from what it is: `("var", n)`, `format!("files-shelf:{id}")`.
- **Buttons by risk** (#76): `p.act(id, Act::Danger, icon, text)` (red: delete, revoke, kill),
  `Act::Edit` (yellow), `Act::Add` (green), `Act::Caution` (amber: stop, open a session);
  `p.button(…)` for the rest, `tool(…)` for a small icon. The colours are the theme's `button_*`.
- **Menus** are lists of `Item`s (`menu.rs`), shown with `menu::open` where the mouse is.
- **Dialogs** (`ui::Dialog`) are drawn over the whole window by `dialogs::all` while the model or the
  drafts ask for them; they open centred, are dragged by the title and answer Escape with their
  `close`. Telepad never opens a second OS window.
- **Keys.** GPUI resolves key bindings before a page sees the key. The editor and the file windows
  therefore use `cx.intercept_keystrokes` and take a key only while their part has the focus, no
  menu is open and no dialog asks.
- **Dragging.** `.on_drag(value, ghost)` with `.on_drop::<T>` / `.can_drop` / `.drag_over`; files from
  the system arrive as `ExternalPaths`. GPUI drags with the left button only: the file panes follow
  the right one themselves (`Fm::right`). `ui::Edge` is the line dragged to resize a part.
- **A new file operation** reports what it did as `files::undo::Change`s in its `Report`; with that
  Undo and Redo work without more code (#255). An operation without changes is not offered.
- **Theme.** `theme.rs` writes Telepad's light and dark colours into gpui-kit's theme and has a
  `Palette` for colours asked for by meaning (`pal(cx).warning`, never a hue). Its values are `Ink`s,
  which only `theme.rs` can make: no hex value outside `theme.rs` and `schemes.rs` (#301). A new role
  gets a light and a dark value; a test checks the contrast of text. A rounded border is
  `.framed(radius, t)`.
- **Icons** come from the Phosphor font (`icons.rs`: `icons::STACK`, `icons::label(icon, text)`).
- **Tests** need the label of what they click: `.role(…)`, `.aria_label(…)` and `.test_support()` on
  an own element (gpui-kit's buttons have them). `.test_support()` wraps the element in test builds,
  so functions return `impl Part`, not `Stateful<Div>`.
- **Moving parts** are `turn::Spinner` and `turn::Fan`: an svg with a timed rotation
  (`with_timed_transformation`), painted once and turned by the window in the scene it already has
  (30 steps a second, 8 where the processor draws). Never `cx.notify` on a timer or
  `with_animation` for something that turns: both build the page again for every step (#296).
- **When something is drawn again (#296).** Every inner window's page is a `desk::PageView`,
  drawn `.cached()`: GPUI keeps what it painted until the view is told otherwise. A page view is
  built again when `Core` notifies (the model or the drafts changed) — the focused window in the
  same frame, the others once changes pause for 50 ms (at the latest 250 ms), together, so a key
  press costs one page —, when something inside it notifies (a field, a fold, a table's own state:
  that page at once), and once a second only if it showed the time
  when it was last built: read the time for something shown with `clock::now()` /
  `clock::since(t)` (`hosts::ago` does), never `Instant::now()`, or the age stands still; write it
  with `clock::short`. The
  top bar, a spinner or another window leave it as it is. Views inside a page (`Fm`, `Ed`,
  `Browser`) observe `Core` only to prepare what they draw, without `cx.notify`: they are drawn
  again with their page. The runtime's tick draws nothing when it
  changed nothing (`Runtime::frame` says so), and background results are drawn at most ten times
  a second (`core.rs: FRAME_GAP`).
- **Long lists build only what shows**: a table of many rows is `Kind::Fill` (`uniform_list`);
  a page of parts of different heights uses `ui::lines(key, sig, count, …)`, a `list` measured
  again only when `sig` changes (measuring asks for another frame). The Docker / Podman page is
  one (a stack's head and each of its hosts are lines), and the Hosts cards (a line of as many cards
  as fit the width).
- **`TELEPAD_PERF=1`** prints, once a second on stderr, the frames drawn, their time and which pages
  were built and how long they took; `TELEPAD_PERF=2` every frame. `cargo test --release -p telepad-gui perf -- --ignored
  --nocapture` times a redraw with 60 made-up hosts and 600 containers; `tests_perf.rs` also counts
  which pages a change builds.
- **Linux.** Without hardware Vulkan (virtual machines) `main` starts Telepad again on X11
  (XWayland) with OpenGL, also in software: `platform::opengl_without_a_graphics_driver`. GPUI opens
  no Wayland window without Vulkan, and Mesa's software Vulkan drew a black one on Ubuntu 22.04.

## Inner windows and workspaces

Telepad is one OS window with pages as windows inside it (WinBox style). The model is in
`crates/telepad-app/src/workspace.rs`, the drawing in `crates/telepad-gui/src/desk.rs`.

- **`Win`** names a page: `Win::Overview`, `Win::Host`, `Win::Portainer(id)`,
  `Win::PtStack(id)`, `Win::Files(id)`, … Opening a page that is open already raises it.
- **`Group`** is one inner window: its `tabs: Vec<Win>`, the `active` tab, `rect`,
  `minimized`, `maximized`, a `raise` counter, and `unsnap` (the size before a snap layout).
- **`Workspace`** keeps the groups and their order, and offers `open` (a new window starts
  maximized (#326); one that is open already is raised as it is), `close`, `update(WsMsg)` (move, resize, minimize, maximize, tabs, snap), `save` / `restore` of a
  layout string, and `sync` (closes windows whose session is gone).
- `Desk` (`desk.rs`) draws each group as a positioned element with its own title bar, handles
  dragging and resizing, and paints the snap preview and the snap-layout picker above them. What a
  page shows is chosen by `content(core, win, cx)` in `shell.rs`.
- **Named workspaces** (`WkMsg`) are saved in `preference.db` (`crates/telepad-core/src/prefs.rs`)
  as a layout string per workspace; session windows are saved as keys like
  `files:<alias>`, `db:<target>`, `portainer:<name>`, `group:<name>`, and reopened when the
  workspace comes back.

To add a page: a `Win` variant, its title and first size in `pages.rs`, a
branch in `content` (`shell.rs`), a sidebar button or another way to `open` it, and — if it should
come back with a workspace — a layout key in `Workspace::save` / `restore`.

## The table component

Every table is built with `crates/telepad-gui/src/table.rs`. Its state lives in `telepad-app`
(`grid.rs`, `pager.rs`) so it can be tested.

| Piece | Where | What it is |
|---|---|---|
| `Col` | `table.rs` | one column: `Col::new(title)` (as wide as its text, sorts, filters, exports), `Col::action(title, width)` (buttons: none of these), `.width(w)`, `.grow()` (takes spare room), `.keep()` (names: never cut for others), `.least(w)`, `.beside(w)` (room for an icon), `.mono()`, `.named(…)` (for icon-only titles), `.tip(…)` |
| `Table::new` | `table.rs` | rows in memory: you hand it `cells: Vec<Vec<String>>`; it filters and sorts by itself with the `TableState` under its key in `Drafts::tables` |
| `Table::controlled` | `table.rs` | the view keeps its own order (Hosts, file panes, database grid, Log info): `Controlled { sort, on_sort, filters, set_filter, rows, all, text }` |
| `.kind(Kind::Fill)` | `table.rs` | fills the height left and scrolls (only visible rows are made); without it as tall as its rows |
| `.cell(…)`, `.menu(…)`, `.on_click` / `.on_double` / `.on_row` | `table.rs` | draw a cell (`None` = its text), own right-click items, clicks |
| `.selected`, `.scroll_to`, `.reorder`, `.rows_with`, `.right_drag` | `table.rs` | selection, drag to reorder, what a page adds to a row (dragging, an outline) |
| `.paged(p)`, `.paged_by(…)`, `.served(…)` + `.filters_sent(…)` | `table.rs` | pager over rows in memory; pages and filters a server answers |
| `TableState` | `telepad-app/src/grid.rs` | `sort: Option<(col, Dir)>`, `filters: Vec<String>`, `pager: Pager` |

**A new table** — the databases of the Host tab (`database.rs`):

```rust
let cells = s.databases.iter().map(|n| vec![
    n.info.name.clone(),
    n.info.size.map(human_size).unwrap_or_default(),
]).collect();
let table = Table::new(
    p,
    format!("db-host:{id}"),                       // TableState in Drafts::tables
    format!("Databases of {}", s.target.address),  // title of exports
    vec![Col::new("Database").keep(), Col::new("Size")],
    cells,
)
.kind(Kind::Fill)
.cell(move |row, col, p| {
    let database = names.get(row).filter(|_| col == 0)?.clone();
    Some(p.link(("db", row), database.clone())
        .on_click(p.send(db(DbMsg::SelectDatabase { id, database })))
        .into_any_element())
});
```

Things to know:

- **`cells` is the truth for sorting, filtering and exports**, even when a cell is drawn as
  a bar, a link or a coloured label. Put the plain text there (`"75%"`, `"1.5 GiB"`,
  `"192.0.2.9"`): sorting understands numbers with units and addresses
  (`grid::compare` / `grid::natural` / `grid::value`), and `filter_match` compares by value
  (`>50` finds `75%`).
- **Rows passed to your closure are source rows**, not drawn positions: index your own
  data with `row`, never with a counter.
- **Buttons in a row** go in a `Col::action("", width)` column.
- **Right-click menu.** Your items come first (`.menu`), then the component adds
  Filter by *column*: *value*, Clear All Filters, Export as CSV / Excel / PDF and Copy as JSON.
  Exports take every row the filters let through, in the shown order, from all pages,
  without button / icon columns; they become `Msg::Table(TableMsg::Export …)` and the runtime
  writes the file (`telepad-core/src/table_export.rs`).
- **Widths.** Columns are fitted to their text and fill the page (`fill_widths`); a width the
  user drags is kept by the table until a double-click on the border or *Auto-fit columns*.
- **Filter row rules** (`grid::filter_match`): text = contains (any case), `=x` equal, `!x`
  not equal, `>x` / `<x` (numbers by value, else text order — dates work as text), `NULL`
  empty, `!NULL` has a value.

## The searchable value list

The funnel at the end of each filter box (#170) opens a list of that column's values. It is
drawn inside `table.rs` (`struct Values`, `value_list`), with the
logic in `grid.rs` so it is tested without a GUI:

```rust
// grid.rs
pub const VALUES_CAP: usize = 500;
pub fn distinct_values<'a>(cells: impl IntoIterator<Item = &'a str>, cap: usize) -> Vec<String>;
pub fn search_values<'a>(values: &'a [String], query: &str) -> Vec<&'a str>;
pub fn row_matches_except(cell: &dyn Fn(usize) -> String, filters: &[String], skip: usize) -> bool;
pub fn exact_filter(value: &str) -> String;   // "Data" → "=Data", "" → "NULL"
```

1. When the funnel opens, the component walks the rows that pass **every other** filter box
   (`row_matches_except(…, skip = this column)`) — so every value offered gives results — and
   collects the column's values with `distinct_values` (trimmed, once each ignoring case,
   natural order, empty last, at most `VALUES_CAP`).
2. Typing in the list's search field narrows it with `search_values` (contains, any case).
3. Picking a value writes `exact_filter(value)` into the box; *Clear filter* empties it. The
   table then filters as if the user had typed it.

For `controlled` tables the "every other box" walk needs all source rows: pass them in
`Controlled::all`. Pass `None` when the rows are already filtered elsewhere (the database grid
filters on the server, so its list holds the loaded rows only).

## Paging and continuous mode

Tables with `.paged(p)` have a pager bar under the rows; the state is
`telepad_app::pager::Pager` (inside `TableState`):

| Field / function | Meaning |
|---|---|
| `per_page`, typed rows per page | empty means `EMPTY_SIZE` (100); above `ASK_ABOVE` the bar asks before applying, `MAX_SIZE` caps it |
| `range(total)` | `(start, end, page_count)` of the rows to draw |
| `go(Go::First / Prev / Next / Last, total)`, `apply_page` (the typed page number), `apply_per_page` | the footer buttons and boxes |
| `record_info(total)` | "Record [a - b] of n" |
| `continuous`, `toggle()` | continuous mode: no pages, rows load as you scroll |
| `start_mode(width)` | a table first shown narrower than `NARROW` (768 points) starts continuous |
| `wants_more(total, near_bottom, fits)` / `more(total)` | load the next batch when scrolled near the bottom, or while the rows do not fill the view (up to `FILL_MAX`) |
| `reset()` | back to the first row (a new sort, filter or page size) |

`.paged(p)` does all of this for rows in memory. A server-backed table (the database grid) uses
`Table::controlled` with `.served(…)`, which sends its messages: `DbMsg::DataMore` appends a page, `DataView::appending`
/ `exhausted` stop it. Use the same pattern for any table whose rows come from somewhere
slow.

## The text editor

One editor serves the file windows, the Portainer stack editor, the Config page's JSON and the
queries of a database window.

| Part | Where |
|---|---|
| Tabs, saving, conflicts, unsaved question, language, indentation per tab | `crates/telepad-app/src/editor.rs` (`FileEditor`, `EdTab`, `EdDraft`, `EdMsg`) |
| Decode / encode keeping CRLF and BOM, find / replace (regex), go to line, `Indent` + `convert_indent` | `crates/telepad-domain/src/files/text.rs` |
| Language detection and the line lexer → `Tok` spans | `crates/telepad-domain/src/files/syntax.rs` (`Lang`, `Lang::detect`, `syntax::highlight`) |
| Read / save with the `Stamp` check, `.telepad-part` + rename | `crates/telepad-core/src/files/edit.rs` |
| Drawing: tabs, find bar, status bar, compare, dialogs | `crates/telepad-gui/src/text_editor.rs` (`Ed`) |
| Formatted view of a text: Markdown → `Block`s with their source line | `crates/telepad-domain/src/files/markup.rs`; drawn by `crates/telepad-gui/src/markup.rs` |
| LaTeX → the same `Block`s | `crates/telepad-domain/src/files/latex.rs` |
| Formula → picture; cache of the window | `crates/telepad-core/src/files/formula.rs`; `crates/telepad-gui/src/formula.rs` |
| Colour schemes, shortcut styles | `crates/telepad-gui/src/schemes.rs`, `keymap.rs` |

**How the text is drawn.** The text area is gpui-kit's `EditorState` (cursor, selection, undo,
line numbers, only visible lines are laid out). `Colours` is its highlighter: it lexes the text with
`syntax::highlight` after a change and hands out token names, which the scheme turns into colours;
files above 2 MiB are drawn without colours. Find matches are range decorations, the lines of a
compare line decorations.

**Text and draft.** The draft has the text, the `EditorState` a copy: typing writes the draft
(`Ed::typed`); a draft changed elsewhere (Reload, Convert indentation) is put into the area as one
step to undo (`put`), cursor and scroll position stay.

**Keys** (#205). `Ed::key` sees every key before GPUI's bindings and looks it up in the chosen style
with `keymap::press`, which also follows sequences of two keys (Ctrl+X Ctrl+S). Commands on the text
run as the area's own actions (`Undo`, `Paste`, …) or on the text with the helpers of `text.rs`.

**Code, Preview, Side by side** (#327). `EdTab::view` (`EdMsg::SetView`; only languages with
`markup::has_preview`) says what a tab shows. The blocks are made on a background thread once typing
rests (`Ed::read_sheet`), and only the blocks that changed are measured again (`markup::unchanged` →
`ListState::splice`). For linked scrolling every block knows its source line: `block_at` / `line_at`
translate, `Ed::sheet_drawn` looks after each drawing which half moved, and only the half in use (mouse
over it, or typing) takes the other one along, so they never chase each other. The file preview (#252)
draws the same blocks, made by its worker thread.

**Formulas and LaTeX** (#328). A run with `Look::math` or a block with `formula` holds TeX source.
`telepad_core::files::formula::draw` makes pixels of it (`latex-rust` → SVG → `resvg`) within limits on length
(`FORMULA_MAX`) and size; `formula::known` maps environments the library lacks. The window keeps the pictures in the
global `Formulas`, by text, colour and size in screen pixels, so a theme or scale change draws them anew. A block on
screen asks with `formula::of`; missing ones are drawn on background threads and the page is drawn again.
`Ed::read_sheet` draws the first 300 before the preview changes. A line with formulas is a wrapping row of words and
pictures set on one baseline (`markup::flow`). `latex.rs` is a reader, not TeX: one pass, arguments looked for at most
2,000 bytes ahead, unknown commands kept as source, no file opened.

**Indentation** (#182) is `EdTab::indent` (detected on load with `Indent::detect`).
`EdMsg::SetIndent` changes what Tab inserts; `EdMsg::ConvertIndent { tab, to, sel }` rewrites
the draft text with `convert_indent` (leading whitespace only; levels are rescaled, a partial
level stays as spaces; YAML refuses tabs via `editor::indent_allowed`). `Indent::parse_size` accepts
`Indent::MIN..=MAX` (1–16).

**Another text in the editor:** a new `Kind` in `text_editor.rs` (where its text is, how it is
written, when it is gone) and `text_editor::view(p, kind, editable)` in the page.

**Adding a language:** a `Lang` variant with its `name()`, a rule in `Lang::detect` (file
name, folder or `#!` line) and a lexer branch in `syntax::highlight` that returns
`(Range<usize>, Tok)` spans; add a case to the detection test in `syntax.rs`.

**Adding a colour scheme:** one entry in `schemes::SCHEMES` (key, name, dark flag,
background, text, line numbers, current line, selection and the seven token colours). The
test `every_scheme_is_readable_and_complete` checks contrast (text and line numbers 4.5 : 1,
tokens 3 : 1) and that the dark flag matches the background.

## Authorization and outside services

Telepad holds no passwords of its own and opens nothing to the network. Everything goes
through what the user already has.

**SSH.** Hosts are reached with the system OpenSSH client and the generated
`telepad.ssh_config` (rendered from `telepad.db`): `ssh -F telepad.ssh_config -T -o BatchMode=yes
-o StrictHostKeyChecking=accept-new -o ConnectTimeout=… <alias> sh -s`, the collection script
on stdin (`crates/telepad-core/src/collector.rs`). `BatchMode=yes` means ssh never prompts: a
key that needs a passphrase must be in the ssh agent. `accept-new` trusts a host key on first
use and refuses a changed one. Host values are passed as separate process arguments, never
through a shell string, and every host field is validated (`HostEntry::validate`) before it
is saved or rendered into the config. Commands Telepad runs on a host are read-only; the
documented exceptions (Docker actions, Authorized keys, file copies, database edits, Portainer
actions, BMC setup, journal access) all start from a user action and are listed in
`AGENTS.md` ▸ Conventions.

**Tunnels.** Databases and Portainers are reached through `ssh -N -L` on the host's normal
login (`crates/telepad-core/src/db/tunnel.rs`):

```rust
// tunnel_args(): the host's own ssh arguments, then
"-N", "-o", "ExitOnForwardFailure=yes", "-o", "ServerAliveInterval=30",
"-L", "127.0.0.1:<local port>:<address on the host>:<port>", "<alias>"
```

`Tunnel::open` picks a free local port, starts ssh and waits until the port accepts
connections; the tunnel closes when the `Tunnel` is dropped, and `close_all` on exit. Nothing
listens on anything but `127.0.0.1` on this computer. (My Computer's databases connect to
`127.0.0.1` directly, without a tunnel.)

**Secrets in the OS password store.** `crates/telepad-core/src/db/secret.rs` wraps the `keyring`
crate (Windows Credential Manager, macOS Keychain, Linux Secret Service):

| Service | Key | Holds |
|---|---|---|
| `Telepad database` | the connection's `DbTarget::key` | database passwords, only when the user ticks *save password* |
| `Telepad Portainer` | `portainer:<name lowercased>` | Portainer API access tokens |
| Windows Credential Manager (`platform.rs`, `CredWriteW`) | `TERMSRV/<address>` | the Remote Desktop password, only when the user saves it; never read back |

The runtime reaches all three only through `telepad-runtime/src/vault.rs` (`Vault`, #299), and only from
a worker thread: on Linux the Secret Service goes over D-Bus and may wait for an unlock prompt, which
would freeze the window. The answer comes back as a `Msg`; meanwhile the dialog shows "saving…" /
"checking…" and its buttons wait. Tests put a fake `Vault` in, so they never touch the real store.

Secrets are never written to `telepad.db`, `preference.db`, `history.db`, an export or a log.
`secret::Secret` prints as `***` in debug output, so it cannot end up in a log by accident, and its
text is wiped from memory when it is dropped or replaced (#301). The text field on screen and the
libraries that send it hold copies of their own, which are not wiped.

**Dumps and SQL files (#244).** *Export database* only reads (`db/dump.rs`: catalog queries,
`SHOW CREATE …`, `SELECT`s through `Session::text_rows` / `Session::stream_rows`), so it runs on
Read-only connections. *Run SQL file* is the one database path that sends arbitrary statements
from a file; its gate is in `telepad-app/src/db_dump.rs`, not in the view: refused on Read-only
connections, the file planned first without running anything (`db/restore.rs` `plan`: kinds,
`sql::danger`, switches, client commands never sent), the target database name typed exactly,
never from a refresh or the background. The worker's `stop` flag (Cancel) is checked between
statements; PostgreSQL runs in one transaction (savepoints when it goes on past errors).
Files are unpacked by `db/compress.rs` (content decides gzip / zip / plain; size and ratio
caps; zip entries read in memory, never written to disk).

## The Portainer API

`crates/telepad-core/src/portainer.rs` is a small, self-contained client; the app side is
`crates/telepad-app/src/portainer.rs` (pages, Stack page, editor, confirmations) and the runtime
arm `run_portainer` in `telepad-runtime`.

```mermaid
sequenceDiagram
    participant UI as Telepad (runtime thread)
    participant SSH as ssh -N -L (host's login)
    participant P as Portainer on the host (127.0.0.1:port)
    UI->>SSH: Tunnel::open(host, "127.0.0.1", port)
    UI->>P: TLS through the tunnel, Pin verifier checks the SHA-256 fingerprint
    UI->>P: GET /api/status, /api/endpoints, /api/stacks  (X-API-Key: token)
    P-->>UI: JSON → parse_status / parse_endpoints / parse_stacks
    Note over UI,P: changes only after a click (and a confirmation for risky ones)
    UI->>P: POST /api/stacks/{id}/stop?endpointId=…  /  PUT /api/stacks/{id}
    UI->>UI: history.db entry (kind "portainer", no variable values)
```

- **Transport.** No HTTP library: `request_bytes` writes the HTTP/1.1 request by hand (the
  token goes only in the `X-API-Key` header), `parse_response` reads status, headers and a
  plain or chunked body. Reads are `GET` only.
- **TLS and the certificate pin.** Portainer's certificate is usually self-signed, so
  ordinary validation would fail. `rustls` is configured with a custom
  `ServerCertVerifier`, `Pin`:

  ```rust
  impl rustls::client::danger::ServerCertVerifier for Pin {
      fn verify_server_cert(&self, end_entity: &CertificateDer<'_>, …) -> Result<…> {
          let fp = fingerprint(end_entity.as_ref());        // SHA-256 of the DER
          *self.seen.lock()? = Some(fp.clone());          // reported back to the caller
          match &self.want {
              Some(w) if !w.eq_ignore_ascii_case(&fp) => Err(…"not the pinned one"…),
              _ => Ok(ServerCertVerified::assertion()),   // first use, or the pinned one
          }
      }
      // the handshake signatures are still verified (verify_tls12/13_signature)
  }
  ```

  The first good read stores the fingerprint in the `portainers` table; a different
  certificate later is refused (`ReadError::CertChanged`) until the user accepts it — the
  same trust-on-first-use idea as SSH's `accept-new`.
- **Token.** `load_token` / `save_token` / `forget_token` use the `Telepad Portainer` service;
  a missing token is `ReadError::NoToken`, a 401 is `ReadError::Rejected`. `MIN_VERSION`
  (2.11.0) is the oldest Portainer with access tokens.
- **Changes** are `Conn::act(&Action)` and `Conn::update_stack(&StackUpdate, expect)`:

  | `Action` / call | Request |
  |---|---|
  | `StackStart` / `StackStop` | `POST /api/stacks/{id}/start` / `stop` `?endpointId=` |
  | `StackDelete` | `DELETE /api/stacks/{id}?endpointId=&external=false` |
  | `Container { op }` | `POST /api/endpoints/{env}/docker/containers/{id}/{start, stop, kill, restart, pause, unpause}`, `DELETE …/containers/{id}?force=true&v=0/1` |
  | `update_stack` | `PUT /api/stacks/{id}?endpointId=` with the compose file, `Env`, `Prune`, re-pull; it first re-reads the stack and stops with `ReadError::Changed` if its `UpdateDate` moved (unless the user chose Overwrite) |

  The app decides which actions need a confirmation (`needs_confirm`: every stack action;
  for containers only the risky ones, `ContainerOp::risky` = kill and remove; a stack delete
  needs the name typed), and the runtime writes each change to
  `history.db` (kind `portainer`). Nothing is sent from a refresh or in the background.
- **Fixtures.** The parsers are tested against JSON in `crates/telepad-core/tests/fixtures/portainer/`;
  `telepad-check --portainer <name> [--stack <stack>]` reads a real one headless (variable
  names only, never values).

## Security checks

The Security page (#235-#240) has three parts, each in its own crate:

| Part | Where | What |
|---|---|---|
| Read | `telepad-domain/src/secread.sh` | One read-only POSIX `sh` script for every security read. Its first stdin line is the mode (`live`, `slow`, `integrity`, `appscan`, `hunt`, `logs`); later lines are data. Output: `===SECMETA===` … `===SECEND===` with sections |
| Rules | `telepad-domain/src/security/` | `parse.rs` turns a run into facts, `eval.rs` turns facts + baseline + settings + IOCs into `Finding`s. Pure |
| State | `telepad-app/src/security.rs` | Keeps the inputs (settings, accepts, baselines, IOCs, job results), calls `refresh` after each read and sets the host's flag |

How `secread.sh` runs:

- **Collection.** `collector::Scope::script` replaces `#@SECREAD@` in `script.sh` with
  `security::collect_block()`: the script as the shell variable `TPSEC`, then `tp_sec live`
  every round and `tp_sec slow` with the slow tier. `tp_sec` pipes the mode into the helper
  through `sudo -n` when it is set up, else into `sh -c "$TPSEC"` as the login user.
- **Jobs.** `collector::run_security_job(settings, host, mode, data)` sends
  `security::job_script(mode, data)` (the script and the data as two quoted here-documents)
  with its own time limit. The app starts them as `ScEffect::Job`; the runtime runs at most
  four at once.

Rules for the script: it only reads; every command is guarded and `timeout`-limited; output
is capped; data lines are compared with `grep -F` / `find -name` / `test`, never evaluated;
`N|<what>` says what could not be read (shown as **Needs read access**, never as OK); no
`/etc/shadow`, private keys or process environments; lines that may hold secrets go through
`security::mask` in the parser.

### Adding a check

1. Print the facts from `secread.sh` in an existing or new section of the right mode
   (`live` every round, `slow` every 6 hours, a job for anything slow).
2. Parse them in `security/parse.rs` into a field of `LiveSec` / `SlowSec` / a job result, with
   a fixture line in `tests/fixtures/security/*.txt` and a parser test.
3. Add the check to `CHECKS` in `security/mod.rs` (id, title, needs root, what to do).
4. Write the rule in `security/eval.rs`: push `Finding::new(check, severity, key, detail)`.
   The key must be stable across reads (a path, a port, a fingerprint — not a pid), because
   accept marks are keyed by host + check + key. A finding about something the user may
   *approve* sets `approve: Some(Item)` and adds the item kind to `baseline::items` /
   `eval::kind_group`.
5. Add an `eval.rs` test and, when it needs app state, a behaviour test in
   `tests_security.rs`. Document the check in the manual's Checks table.

### Certificates

The certificate read (#233, #234) is the `certs` mode of the same script, started as
`Job::Certs` with the slow tier. It prints one line per certificate with fields split by
0x1f, because the probes run in parallel (8 at a time) and a single `echo` of less than 4 KiB
is never mixed with another; `certs::parse` reads them and `certs::evaluate` applies the
checks. Port probes only ever connect to `127.0.0.1` on the host. Marks ("expected" /
"watch") are accept marks with the checks `cert_expected` / `cert_watch` and the key
`Cert::key()`.

### The helper's hash

The helper of #236 is `secread.sh` itself; Telepad compares the SHA-256 the installed helper
reports with `helper::expected_sha()`. **Whenever `secread.sh` changes, add the previous
release's hash to `helper::KNOWN_OLD`** (and bump `TPV` / `SCRIPT_VERSION` when its output
changes), so an older helper shows as *outdated* (Warn: set it up again) instead of *changed*
(Fail). The setup script travels `gzip | base64` on the terminal's command line
(`collector::security_helper_args`); keep it under Windows' 32 767 characters (test
`gzip_matches_known_output_and_shrinks_the_setup`).

## Persistence

| File | Module | Notes |
|---|---|---|
| `telepad.db` | `telepad-core/src/store.rs` | hosts, settings, groups / clusters, database connections, Remote Desktop settings, Portainers. `PRAGMA user_version` is the schema (`SCHEMA_VERSION`); `Store::open` migrates step by step. `schema_meta.min_compatible` (#180) says which older schema can still use the file: bump `SCHEMA_VERSION` for every schema change and `MIN_COMPATIBLE_SCHEMA` only when older builds would misread the file. `check_newer_schema` looks read-only first, so a too-new file is never opened for writing |
| `telepad.ssh_config` | `store.rs` | generated from `telepad.db` on every change (atomic write); never edit |
| `preference.db` | `prefs.rs` | named workspaces and their layouts |
| `history.db` | `history.rs` | transfers, file operations, SQL log, Portainer changes; 90 days / 50 000 rows; `mask_secrets` hides passwords in SQL |
| `update.db` | `strategy.rs` | Update Strategy, paused hosts, last known static / slow facts |

Each of the four SQLite files has its own writer thread in the runtime and is flushed on exit;
`update()` only emits effects such as `Effect::SaveUiPrefs`.

The **Config page** (#226, `telepad-core/src/config_bundle.rs`) turns all of this into one
JSON document (`TelepadConfig`) and back. Storage stays SQLite; JSON is only the editable and
exported form. A save or import is previewed (`preview` → `AreaChange` per area) and written
only on Apply: `backup` copies the databases first (`VACUUM INTO`), `apply_store` writes
`telepad.db` and `.env` in the runtime, and `update()` merges the workspaces and the strategy
(`merge_workspaces`, `merge_paused`) and saves them through the same writer threads as
always, so no thread writes over an import. A new setting that should travel needs nothing
extra when it lives in the `settings` table; a new table needs a field in `TelepadConfig`,
its `collect` / `apply_store` / `preview` lines and a round-trip test.

## Testing

| Kind | Where | Run |
|---|---|---|
| Behaviour of `update()` (no GUI, no network) | `crates/telepad-app/src/tests*.rs` (one file per feature) | `cargo test -p telepad-app` |
| Parsers against captured output | `crates/telepad-domain/src/parse.rs` + `tests/fixtures/` | `cargo test -p telepad-domain` |
| The layers: no I/O and no other library in `telepad-domain` / `telepad-app` | `crates/telepad-domain/tests/boundary.rs` | `cargo test -p telepad-domain` |
| Pure helpers (filters, indentation, key formats, SQL quoting) | next to the code, `#[cfg(test)]` | `cargo test --workspace` |
| The window: clicks, typing, dragging and keys on the real pages, without a screen; contrast of the themes and schemes | `crates/telepad-gui/src/tests.rs`, `theme.rs`, `schemes.rs` | `cargo test -p telepad-gui` |
| The window on a real system: it opens and draws | `scripts/try-window.sh` (CI, on machines without a graphics card) | `sh scripts/try-window.sh target/release/telepad` |
| The runtime without a window, against a live SSH server | `crates/telepad-runtime/src/tests.rs` (`Rig`) | `cargo test -p telepad-runtime live_` with `TELEPAD_TEST_SSH` |
| Live services | env vars: `TELEPAD_TEST_SSH` (the `tests/sshd` lab image), `TELEPAD_TEST_MYSQL`, `TELEPAD_TEST_PG`, `TELEPAD_TEST_KEYGEN`, … | `cargo test` with the variable set |

`cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and
`cargo test --workspace` must pass before a change goes in; CI runs them on Windows, macOS and
Linux. Test data uses documentation addresses (`192.0.2.0/24`, `198.51.100.0/24`) and made-up
names, never a real inventory.

**Screenshots** for the manual come from a demo lab: a few `tests/sshd`-style containers with
the Docker CLI as made-up hosts on `127.0.0.1`, a Docker-in-Docker engine with demo stacks, a
second one in swarm mode, and a local Portainer CE that shares the network of one of the demo
hosts (so Telepad reaches it through its normal SSH tunnel). Start Telepad with
`--db <demo folder>\telepad.db --config <demo folder>\config` so nothing of your own inventory
appears.
