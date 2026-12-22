# Telepad: what the architects review needs to know

`AGENTS.md` is the source of truth; this page only maps the review's pillars to it.

## Layers

| Pillar term | Telepad |
|---|---|
| Presentation | `telepad-gui` (GPUI through gpui-kit). Pages are functions `fn(&P) -> element` |
| Application | `telepad-app`: `State`, `Msg`, `Effect`, pure `update(&mut State, Msg, now) -> Vec<Effect>` |
| Infrastructure | `telepad-runtime` (runs every `Effect`, the only app code doing I/O) and the adapters in `telepad-core` |
| Domain | `telepad-core` (`model`, `parse`, `eol`, `security::eval`, `certs::evaluate`, …), still in one crate with the adapters: known, #302 |
| Ports | the `Effect` enum (commands) and `Msg` (results); there is no use-case trait layer, and none is wanted |

Allowed dependencies: `telepad-gui -> telepad-runtime -> telepad-app -> telepad-core <- telepad-check`.
`telepad-app` must use nothing of `telepad-core` that does I/O (today only the constant
`platform::RDP_CREDENTIALS`).

## Decisions that are not findings

- Views change `Drafts` (UI-only state: form text, filters, selection) through `P::edit`; the model changes
  only in `update()`.
- Native file dialogs (`rfd`) are the one blocking call allowed on the UI thread.
- Nothing changes a remote host except the confirmed actions listed in AGENTS.md Conventions (terminal
  actions after Enter, typed `add` / `revoke`, SQL after preview, file operations on a user action,
  Portainer API changes from a button).
- `serde::Serialize` on the report model (`telepad-core/src/model.rs`) is today also the `telepad-check
  --json` format: known, #302.
- Errors are mostly `Result<_, String>`; branching on their text is known, #300.

## Patterns to check against

- **Pages are cached views** (`desk::PageView`, #296): rebuilt on a model change (the focused window at
  once, the others after a pause), on their own notify, and once a second only if they read
  `clock::now()` / `clock::since()`. Time shown on a page never comes from `Instant::now()`.
- **Views inside a page** (`Fm`, `Ed`, `Browser`) observe `Core` without `cx.notify()`: they are drawn
  with their page.
- **Spinner and fans** are `turn::Spinner` / `turn::Fan` (timed transformation in the scene); never a timer
  that notifies.
- **Long pages** use `uniform_list` (tables of `Kind::Fill`) or `list` with a keyed `ListState` measured
  again only when a signature of its lines changes (`docker.rs: Stacks`, `hosts.rs: Cards`; a shared
  helper is #301).
- **Tables** are `crate::table` (`Table::new` / `Table::controlled`).
- **Secrets** are `telepad_core::db::Secret` (redacted `Debug`, not wiped yet: #301); passwords and tokens
  live only in the OS password store. Password-store calls on the UI thread are known, #299.
- **`unsafe`** exists only in `telepad-core/src/platform.rs` (Windows: Credential Manager, storage
  property), each block with a SAFETY comment.
- **Remote script** (`telepad-core/src/script.sh`, `secread.sh`): POSIX `sh`, BusyBox-safe, every command
  guarded, `sudo -n` only.
- Host values go to processes as separate arguments, never through a shell string.

## Tests

- Behaviour: `crates/telepad-app/src/tests*.rs` (no GUI, network or database).
- Parsers: fixtures in `crates/telepad-core/tests/fixtures/`.
- Window: `crates/telepad-gui/src/tests.rs` (headless clicks, keys, drags) and `tests_perf.rs` (what a
  change builds again; timings with `--release --ignored`).

## Commands

```
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo tree -e normal -p telepad-app --depth 1      # the logic crate's dependencies
cargo test --release -p telepad-gui perf -- --ignored --nocapture   # redraw times, 60 made-up hosts
TELEPAD_PERF=1 target/release/telepad --db <copy> …  # frame and page times of the real window (2: every frame)
```

Run the real window only on copies of the data files (`--db`, `--prefs`, `--history`, `--update-db`),
never on the owner's own.

## Where findings go

- A merged issue: through the `reviewer` skill (reopen / comment / new issue, with the owner's OK).
- New work: through `planner`. The owner decides before anything is filed.
