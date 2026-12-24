# telepad-runtime

`crates/telepad-runtime` — runs what `update()` asks for. It executes the `Effect`s of
[`telepad-app`](telepad-app.md) with [`telepad-core`](telepad-core.md) and turns the results into
`Msg`s. It knows no GUI toolkit (#274), so any window can use it.

[Back to the developer guide](../DEVELOPER_GUIDE.md#crates) · other crates:
[telepad-core](telepad-core.md) · [telepad-app](telepad-app.md) · [telepad-gui](telepad-gui.md) ·
[telepad-check](telepad-check.md) · outside libraries: [DEPENDENCIES.md](../DEPENDENCIES.md)

## At a glance

| | |
|---|---|
| Kind | library (`telepad_runtime`) |
| Used by | [`telepad-gui`](telepad-gui.md) |
| Depends on | `telepad-core`, `telepad-app`, `rfd`, `raw-window-handle`, `arboard` — **never GPUI or another GUI toolkit** |
| Size | ~5 000 lines |
| Tests | `cargo test -p telepad-runtime`; the live ones (`live_*`: undo, move, preview, thumbnails, transfer queue) need `TELEPAD_TEST_SSH` and run in CI's `files-live` job |

## Rules

- **It is the only code of the app that touches the outside world** (database, ssh, network,
  files, clipboard, OS). Slow work runs on threads; **the UI thread never waits on ssh or the
  network**. Native file dialogs do not block either: see [File dialogs](#file-dialogs).
- **It changes no state**: results go back as `Msg`s through `update()`.
- **What it needs from a window goes into the `Window` trait**, nothing else.

## Modules

| Path | What it runs |
|---|---|
| `src/lib.rs` | `Window`, `Runtime` (start, `frame`, `dispatch`, `run`: the quick effects and the way to the others), `background`, `spawn` |
| `src/rdp.rs`, `src/inventory.rs` | Remote Desktop effects (open, settings, saved password); hosts, groups, import and export |
| `src/dialog.rs` | Native file dialogs: `Runtime::pick`, `Dialog` (#337) |
| `src/files.rs` | File windows: `run_files`, with `files/connection.rs` (the worker that lists, loads and saves), `look.rs` (previews, search, sizes, checksums), `archive.rs`, `copies.rs` (transfers, rsync, Synchronize) |
| `src/file_workers.rs` | Threads of a file window: browse worker (`FileJob`), thumbnails, previews, extra logins of a transfer, verify, disk use |
| `src/db.rs` | Database windows: `DbWorker`, `run_db`, one job after the other (`db_job`), dumps; `db/connection.rs` (the worker), `db/files.rs` (exports, imports, SQL files) |
| `src/portainer.rs` | Portainer reads and changes, their log entries |
| `src/security.rs` | Security jobs, helper terminals, Hunts, certificates |
| `src/schedule.rs` | `update.db` (strategy, last known facts) and the ping rounds |
| `src/history_log.rs`, `src/workspaces.rs` | The writer threads of `history.db` and `preference.db` |
| `src/keys.rs`, `src/hostsync.rs`, `src/config_page.rs` | My keys and Log info; Host Management; Config page and host export |
| `src/local.rs` | Changes of My Computer: uninstallers (#332), Windows features (#333), each on its own thread |
| `src/vault.rs` | The OS password store (`Vault`, #299) |
| `src/tests.rs` | Tests, the live ones with `Rig` |

Each area is an `impl Runtime` block with its `run_…` function; `lib.rs` only sends an effect there.

## The window

```rust
pub trait Window: Send + Sync {
    fn repaint(&self);                       // a result is there: call frame() and draw
    fn focused(&self) -> bool;               // notifications only when it is not (#256)
    fn copy_text(&self, text: String);
    fn open_dialog(&self, dialog: Dialog);   // later, when nothing is borrowed (#337)
    fn close(&self);                         // the updated Telepad has started
    fn pdf_fonts(&self) -> Vec<Arc<[u8]>>;   // the fonts it draws with, for PDF exports
}
```

It is called from any thread. A new window implements it (GPUI: `telepad-gui/src/core.rs`), makes
a `State`, calls `Runtime::start`, then `frame` and `dispatch` as below, and on exit `flush_prefs`,
`flush_history`, `flush_strategy` and `shutdown`. The tests use `NoWindow`.

## File dialogs

A native dialog runs a message loop of its own, and on Windows that loop also runs GPUI's tasks. Opened
inside `dispatch`, while the app is borrowed, the next task borrows it again and the process ends (#337). So:

```rust
let ask = rfd::AsyncFileDialog::new().set_title("Export history");
self.pick(Pick::Save, ask, move |rt, path| {   // None: cancelled
    let path = path?;
    rt.background(Msg::Notice, move || Msg::Notice(write(&path)));
    None
})
```

1. `pick` keeps what follows the choice and gives the window a `Dialog`; `dispatch` returns at once.
2. The window calls `dialog.over(window)` and `dialog.open()` on its own thread, outside every update, and
   awaits the future in the background (`telepad-gui/src/core.rs`, `Ask::Dialog`).
3. The choice comes through a channel; the next `frame` runs what follows. It is on the UI thread, so files are
   read and written in `background`.

One dialog at a time: a second `pick` is cancelled with a notice. A `Dialog` dropped without an answer counts as
cancelled. Tests answer with `Dialog::choose`. `clippy.toml` refuses the blocking `rfd::FileDialog`.

## Runtime

`Runtime` (`src/lib.rs`) owns everything that is not state:

| Field | What it is |
|---|---|
| `win` | the window (`Arc<dyn Window>`), so threads can call `repaint()` when a result arrives |
| `ws`, `ssh` | the opened `telepad_core::Workspace` (store, config path) and ssh settings |
| `collector` | the collection worker pool and its `Receiver<collector::Update>` |
| `tx` / `rx` | channel for results of all other background threads, already as `Msg` |
| `db` | one worker thread per database window (dropping it closes the connection and tunnel) |
| `files` | one browse worker (one SFTP connection) and transfer cancel flags per file window |
| `prefs`, `history`, `strategy` | one writer thread each for `preference.db`, `history.db`, `update.db` |
| `paths` | every configuration file (`config_bundle::Paths`) for the Config page (#226): load, export (zip on a thread), import and apply on worker threads (backup, history in one transaction, then the settings, with their own database connections, #313) |
| `applying` | the import being written; closing Telepad waits for it |
| `vault` | the OS password store (`vault::Vault`, #299): `OsVault` in the program, a fake in tests; called only from worker threads (`background`), never inline |
| `sec_slots`, `sec_cancel` | security jobs (#237 integrity, #240 application scan, #238 Hunt): at most `SEC_JOBS` (4) run at once; cancelled hunts do not start their queued hosts |

Three entry points, called by the window's program (`telepad-gui`: `app.rs`):

- `Runtime::start` — opens the workspace, starts threads, sends the first messages.
- `Runtime::frame(&mut State)` — before drawing, and whenever `repaint()` was called: drains the channels (`try_recv`, never
  blocking) and dispatches the `Msg`s they hold.
- `Runtime::dispatch(&mut State, Msg)` — calls `telepad_app::update`, then runs each returned
  `Effect`: quick ones inline (save a host, read the clipboard), slow ones on a thread that
  later sends a `Msg` through `tx`.

```
frame N:   views::draw ──Msg──► dispatch ──update()──► Effect::Collect ──► worker thread
frame N+k: runtime.frame ◄── channel ◄── worker done        (win.repaint())
           dispatch(Msg::Collected) ──update()──► model changed ──► next draw shows it
```

## Adding an effect

1. Add the variant to the `Effect` (or `FmEffect`, `DbEffect`, …) in `telepad-app` and return it
   from `update()`, with a test there.
2. Run it here, in the module of its area: inline when it is quick, else on a thread that sends a `Msg` and calls
   `win.repaint()` (`Runtime::background` does both; `Runtime::spawn` for jobs that send more than one). Both take
   first what to answer when the job panics (#315): the message with the error, so no page waits for ever.
3. The compiler names every place that is missing: the matches have no catch-all arm.
