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
| Kind | library (`telepad_runtime`: `src/lib.rs`, `src/vault.rs`) |
| Used by | [`telepad-gui`](telepad-gui.md) |
| Depends on | `telepad-core`, `telepad-app`, `rfd`, `arboard` — **never GPUI or another GUI toolkit** |
| Size | ~4 500 lines |
| Tests | `cargo test -p telepad-runtime`; the live ones (`live_*`: undo, move, preview, thumbnails, transfer queue) need `TELEPAD_TEST_SSH` and run in CI's `files-live` job |

## Rules

- **It is the only code of the app that touches the outside world** (database, ssh, network,
  files, clipboard, OS). Slow work runs on threads; **the UI thread never waits on ssh or the
  network**. Native file dialogs (`rfd`) are the one allowed blocking call: they are modal by nature.
- **It changes no state**: results go back as `Msg`s through `update()`.
- **What it needs from a window goes into the `Window` trait**, nothing else.

## The window

```rust
pub trait Window: Send + Sync {
    fn repaint(&self);                       // a result is there: call frame() and draw
    fn focused(&self) -> bool;               // notifications only when it is not (#256)
    fn copy_text(&self, text: String);
    fn close(&self);                         // the updated Telepad has started
    fn pdf_fonts(&self) -> Vec<Arc<[u8]>>;   // the fonts it draws with, for PDF exports
}
```

It is called from any thread. A new window implements it (GPUI: `telepad-gui/src/core.rs`), makes
a `State`, calls `Runtime::start`, then `frame` and `dispatch` as below, and on exit `flush_prefs`,
`flush_history`, `flush_strategy` and `shutdown`. The tests use `NoWindow`.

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
| `paths` | every configuration file (`config_bundle::Paths`) for the Config page (#226): load, export (zip on a thread), import, apply (backup first) |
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
2. Run it here: inline when it is quick, else on a thread that sends a `Msg` and calls
   `win.repaint()` (`Runtime::background` does both).
3. The compiler names every place that is missing: the matches have no catch-all arm.
