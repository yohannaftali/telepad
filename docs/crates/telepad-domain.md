# telepad-domain

`crates/telepad-domain` — what Telepad knows: hosts, reports and settings as values, the rules
about them, and the parsers of what a host printed (#302). It reaches nothing outside: no file,
process, network, database, environment or clock, and it reads and writes no JSON or TOML.

[Back to the developer guide](../DEVELOPER_GUIDE.md#crates) · other crates:
[telepad-core](telepad-core.md) · [telepad-app](telepad-app.md) · [telepad-gui](telepad-gui.md) ·
[telepad-check](telepad-check.md) · outside libraries: [DEPENDENCIES.md](../DEPENDENCIES.md)

## At a glance

| | |
|---|---|
| Kind | library (`telepad_domain`) |
| Used by | [`telepad-app`](telepad-app.md) (its only dependency), [`telepad-core`](telepad-core.md) (passes the types on), and through it every other crate |
| Depends on | libraries that only compute: serde (the traits), regex, sha2, encoding_rs, semver, thiserror, zeroize |
| Tests | `cargo test -p telepad-domain` (parsers against `tests/fixtures/`, rules next to the code, `tests/boundary.rs`) |

## Rules

- **Nothing outside.** The time, the home folder and the lists of a folder are parameters.
  `tests/boundary.rs` fails when this crate or `telepad-app` names `std::fs`, `std::process`, a
  socket, an environment variable or the clock, or gets a library that is not in its list.
- **Text from outside becomes a checked value where it comes in.** `Alias` (`alias.rs`) is a host's
  name; it can only be made with `parse()` / `TryFrom`, which refuse anything but letters, digits,
  `.`, `_` and `-`. So a `HostEntry` never carries a name that would break the ssh config or an
  `ssh` command line. Text that is refused is not lost: an import lists it (`Inventory::refused`),
  the database read names it (`telepad_core::store::Store::checked_hosts`), a form keeps it as typed
  until it is right (`telepad_app::state::HostText`).
- **Formats belong to the crate that reads or writes them.** The types derive serde's traits, but
  which of them become JSON in a database column, a zip or `telepad-check --json` is decided in
  `telepad-core` and `telepad-check`.
- **No `unwrap()` / `expect()`** on anything that came from a host or a user.

## Modules

| Module | What is in it |
|---|---|
| `alias.rs` | `Alias`, `BadAlias`, `LOCAL_ALIAS` |
| `config.rs`, `hostsync.rs` | `HostEntry`, `Inventory`, groups and clusters; an OpenSSH config parsed, compared, changed and rendered as text |
| `store.rs`, `prefs.rs`, `strategy.rs`, `history.rs`, `config_bundle.rs` | View settings, import modes, workspaces, Update Strategy with the facts kept between reads, log entries, the Config page's document with its checks and preview |
| `model.rs`, `gpu.rs`, `macos.rs`, `eol.rs`, `cluster.rs` | The report of a host and its parts |
| `parse.rs` | The sections of the collection script → `HostReport`; `parse_report(output, swarm)` takes the reader of Swarm's JSON lines from the caller |
| `collector.rs` | `Scope`, `Job`, `Update`, `ReadError`, `Reach`: what is read and what came of it |
| `secread.sh`, `security/`, `certs.rs`, `seclog.rs` | The security script and all rules over its answer: findings, approved baseline, IOC matching, application rules, certificates, log events |
| `files/` | Listings, views, places, file types, archive plans, compare, batch rename checks, transfer settings; the editor's text functions (`text.rs`), encodings (`charset.rs`) and syntax colours (`syntax.rs`); Markdown as blocks to draw, with their source lines (`markup.rs`, #327), LaTeX too (`latex.rs`, #328) |
| `db/` | Engines, targets, tables; SQL quoting, splitting, dangers (`sql.rs`), DDL (`ddl.rs`), import mapping, what a SQL file would do (`restore.rs`) |
| `docker_actions.rs`, `authorized_keys.rs`, `login_log.rs`, `rdp.rs` | Commands and scripts as text, checked and quoted, and the parsers of their answers |
| `portainer.rs`, `local_keys.rs`, `table_export.rs`, `update.rs`, `local.rs` | The values of these features |
| `features.rs` | Windows' optional features (#333): `FeatureName` (checked), `FeatureState`, `Feature::risk`, `FeatureChange` (the only `dism` commands), `change_result` of its exit code, `changed` |
| `programs.rs` | Removing an installed program of this computer (#332): `uninstall_command` makes the only `UninstallCommand`s from a registry entry (quoted and unquoted paths, MSI always `/x {code}`, `rundll32`, `winget uninstall`), else `NoUninstall`; `RunError` |
| `release_sign.rs`, `keys/*.pub` | Signed releases (#316): `signed_sha256` checks the signature of `SHA256SUMS` against the two built-in public keys and gives the hash of one file; `SignError` |
| `secret.rs`, `shell.rs` | `Secret` (masked, wiped); `shell_quote`, `base64` |

## Adding to telepad-domain

- **New section of the script:** a parser here with a fixture in `tests/fixtures/`, a field in
  `model.rs`; the script itself is in `telepad-core`. The compiler then asks
  `telepad-check/src/json.rs` whether `--json` prints the field.
- **New rule or check:** a function over values with a test next to it.
- **It needs a file, a host or JSON:** the function that reads goes into the module of the same name
  in `telepad-core` and hands the value over.
