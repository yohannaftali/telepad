# Telepad: what the architects review needs to know

`AGENTS.md` is the source of truth; this page only maps the review's pillars to it.

## Layers

| Pillar term | Telepad |
|---|---|
| Presentation | `telepad-gui` (GPUI through gpui-kit). Pages are functions `fn(&P) -> element` |
| Application | `telepad-app`: `State`, `Msg`, `Effect`, pure `update(&mut State, Msg, now) -> Vec<Effect>` |
| Infrastructure | `telepad-runtime` (runs every `Effect`, the only app code doing I/O) and the adapters in `telepad-core` (JSON, TOML and SQLite included) |
| Domain | `telepad-domain` (#302): `Alias`, `HostEntry`, `model`, `parse`, `eol`, `security::eval`, `certs::evaluate`, …; `telepad-core` passes its types on under the same module names |
| Ports | the `Effect` enum (commands) and `Msg` (results); there is no use-case trait layer, and none is wanted |

Allowed dependencies: `telepad-gui -> telepad-runtime -> telepad-app -> telepad-domain`, and `gui`, `runtime`,
`check` `-> telepad-core -> telepad-domain`. `telepad-domain` and `telepad-app` do no I/O and read no JSON;
`crates/telepad-domain/tests/boundary.rs` checks it.

## Decisions that are not findings

- Views change `Drafts` (UI-only state: form text, filters, selection) through `P::edit`; the model changes
  only in `update()`.
- Native file dialogs (`rfd`) open only through `Runtime::pick` (#337); nothing blocks the UI thread. A blocking
  `rfd::FileDialog` is a finding (it ends Telepad on Windows; `clippy.toml` refuses it).
- Nothing changes a remote host except the confirmed actions listed in AGENTS.md Conventions (terminal
  actions after Enter, typed `add` / `revoke`, SQL after preview, file operations on a user action,
  Portainer API changes from a button).
- Domain types derive `serde` (a compile-time trait, no format): `telepad-core` stores some of them as JSON.
  `telepad-check --json` has its own types (`telepad-check/src/json.rs`).
- Errors are mostly `Result<_, String>` (text for the user). Where code branches on an error it is a typed
  variant (#300, done): `FileError`, `JobError`, `OpenError`, `SftpError`, `ReadError`. New branching on error
  text is a finding.

## Patterns to check against

- **Pages are cached views** (`desk::PageView`, #296): rebuilt on a model change (the focused window at
  once, the others after a pause), on their own notify, and once a second only if they read
  `clock::now()` / `clock::since()`. Time shown on a page never comes from `Instant::now()`.
- **Views inside a page** (`Fm`, `Ed`, `Browser`) observe `Core` without `cx.notify()`: they are drawn
  with their page.
- **Spinner and fans** are `turn::Spinner` / `turn::Fan` (timed transformation in the scene); never a timer
  that notifies.
- **Long pages** use `uniform_list` (tables of `Kind::Fill`) or `ui::lines(key, sig, count, …)`, which
  measures again only when `sig` changes (`docker.rs: Stacks`, `hosts.rs: Cards`).
- **Tables** are `crate::table` (`Table::new` / `Table::controlled`).
- **Secrets** are `telepad_core::secret::Secret` (redacted `Debug`, wiped on drop, #301); passwords and tokens
  live only in the OS password store, called only through `telepad-runtime/src/vault.rs` on a worker thread
  (#299, done). A password-store call on the UI thread is a finding.
- **`unsafe`** exists only in `telepad-core/src/platform.rs` (Windows: Credential Manager, storage
  property), each block with a SAFETY comment.
- **Remote script** (`telepad-core/src/script.sh`, `secread.sh`): POSIX `sh`, BusyBox-safe, every command
  guarded, `sudo -n` only.
- Host values go to processes as separate arguments, never through a shell string.

## Tests

- Behaviour: `crates/telepad-app/src/tests*.rs` (no GUI, network or database).
- Parsers: fixtures in `crates/telepad-domain/tests/fixtures/` (Swarm, Portainer: `telepad-core`).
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
