# telepad-core

`crates/telepad-core` — the domain and I/O library. Everything that talks to the outside
world (ssh, SQLite, the network, the OS password store, files, processes) or is pure domain
logic (parsers, config rendering, SQL quoting, key formats) lives here.

[Back to the developer guide](../DEVELOPER_GUIDE.md#crates) · other crates:
[telepad-app](telepad-app.md) · [telepad-gui](telepad-gui.md) · [telepad-check](telepad-check.md) ·
outside libraries: [DEPENDENCIES.md](../DEPENDENCIES.md)

## At a glance

| | |
|---|---|
| Kind | library (`telepad_core`) |
| Used by | [`telepad-app`](telepad-app.md) (types only), [`telepad-runtime`](telepad-runtime.md) (calls it), [`telepad-gui`](telepad-gui.md) (types and helpers), [`telepad-check`](telepad-check.md) |
| Depends on | std and outside libraries only — **no GUI toolkit, no other Telepad crate** |
| Size | ~30 000 lines, 40+ modules |
| Tests | `cargo test -p telepad-core` (parsers against `tests/fixtures/`, pure helpers next to the code, live tests behind env vars) |

## Rules

- **No GUI.** Nothing here may depend on GPUI, rfd or arboard. A function that needs
  a file chosen takes the path; the GUI's runtime opens the dialog.
- **OS-specific code only in `platform.rs`**, behind `#[cfg(target_os = ...)]`. The one
  `unsafe` in the project (Windows Credential Manager and the drive property query of #196 via
  `windows-sys`) is there.
- **Read-only on remote hosts.** The collection script and every background read change
  nothing; the few in-app changes (authorized keys, database edits, file operations,
  Portainer actions) are separate functions only called from a user action — see
  [`AGENTS.md`](../../AGENTS.md#conventions) for the full list.
- **No `unwrap()` / `expect()`** on anything that depends on a host, the config or the network;
  errors are `Result<_, String>` or a `thiserror` enum (`store::Error`, `config::ConfigError`,
  `OpenError`, `local_keys::KeyError`).
- **Host values are separate process arguments**, never part of a shell string.
- **Blocking is fine here.** Functions in this crate may block (ssh, SQL, HTTP); it is the
  caller's job (the GUI runtime) to run them on a thread.

## Modules by area

### Workspace and inventory

| Module | What it does |
|---|---|
| `lib.rs` | `open_workspace` finds `config` and `telepad.db` (`data_dir`, `resolve_config`), imports the config on first run, returns a `Workspace { store, ssh_config, imported_from }`; `.env` fallback key (`dotenv_value`); `open_ssh_alias` (used by `telepad --open-ssh`) |
| `config.rs` | OpenSSH config import / export: `HostEntry` (alias, HostName, User, Port, IdentityFile, description, other options, `# telepad:` tags for not-monitored, RDP-only, group, cluster), `HostEntry::validate`, `HostSet` / `SetKind`, rendering the file `ssh -F` reads |
| `store.rs` | `telepad.db` (SQLite): hosts, settings, groups / clusters, database connections, Remote Desktop settings, Portainers; schema version in `PRAGMA user_version` with step-by-step migration; `check_newer_schema` before opening for writing; transactional import (Merge / Replace), `parse_pasted`, JSON + OpenSSH export, generated `telepad.ssh_config` |
| `hostsync.rs` | Host Management: block-preserving model of an OpenSSH config file, compare / apply / diff, safe write (`.bak`, atomic, only if unchanged since loading) |
| `prefs.rs` | `preference.db`: named workspaces and their layouts |
| `history.rs` | `history.db`: log of transfers, file operations, SQL and Portainer changes; trimming, `mask_secrets`, CSV export |
| `strategy.rs` | `update.db`: Update Strategy (intervals, pause), last known static / slow facts, paused hosts |
| `config_bundle.rs` | Config page (#226): `Paths` (every config file, `for_db`), `TelepadConfig` (one JSON document: inventory, settings, database connections, workspaces, strategy, fallback key; `collect`, `to_json`, `parse` + `validate` → `Problem` with line), `preview` (`AreaChange` per area, Merge / Replace), `apply_store` (telepad.db + `.env`), `merge_workspaces` / `merge_paused` (written by the caller's writer threads), `after_import_notes`, `files` (`ConfigFile`), `backup` (`VACUUM INTO` `<file>.telepad-<stamp>.bak`, owner-only), zip `export_zip` / `read_zip` (`Manifest`, 64 MiB per entry), `export_headless` (`telepad-check --export-config`); never a password, token or key |

### Collection

| Module | What it does |
|---|---|
| `collector.rs` | Runs `ssh -F <config> -T -o BatchMode=yes … <alias> sh -s` with `script.sh` on stdin, bounded worker pool, timeouts, `Scope` (which tiers), `carry_over` of skipped facts, ping / TCP `reach` checks; a failed read is a `ReadError` (`ReadErrorKind` for lists, the whole text for the host page, #303), its kind set by `ssh_error` and `after`; results go back as `Update`s over a channel |
| `script.sh` | The remote, read-only POSIX `sh` script, embedded with `include_str!`; one `===SECTION===` per metric (sensors: `THERMAL`, `HWMON`, `NVIDIA` via `nvidia-smi`, `IPMI`); on a Mac also `MACOS` (#306), printed in the daily and in the live part; `TP_STATIC` / `TP_SLOW` switch the slower tiers |
| `parse.rs` | Pure parsers for every section → `model` types; tested against `tests/fixtures/*.txt` |
| `model.rs` | Report types (`HostReport`, disks, sensors, containers, …; `serde::Serialize` for `--json`) and formatting helpers (`human_kb`, `human_uptime`) |
| `cluster.rs` | Docker Swarm and Kubernetes model and parsers |
| `eol.rs` | End-of-support dates per distribution release |
| `macos.rs` | The `MACOS` section (#306): processor, cores by kind, macOS version, uptime, load, memory as Activity Monitor counts it, swap, CPU use |
| `local.rs` | My Computer: collect this PC without SSH (Windows via `sysinfo` and `netstat`; Linux / macOS by running `script.sh` locally) |
| `local/security.rs` | My Computer on Windows (#211): Windows Security (`antivirus`: Defender's `MSFT_MpComputerStatus` + Security Center `productState`, `firewall_profiles` with Group Policy first, `smartscreen`), Windows Update from the local cache (`UPDATE_SCRIPT`, offline search, `parse_update`), installed programs from the Uninstall keys (`parse_reg`, `apps`: no system components / updates, one row per name + version); slow facts kept between reads by `local::keep_slow` |
| `local/sensors.rs` | My Computer sensors on Windows (#193; drives #196: `drive_name` / `drive_temperatures` parse the storage descriptors from `platform::storage_property`, chip `Disk <n>`, LibreHardwareMonitor drive rows dropped when present): `nvidia-smi`, LibreHardwareMonitor's WMI namespace only if it happens to run (never suggested), the ACPI thermal zone as fallback; `merge` (no duplicates) and the note that says why readings are missing (`HostReport::sensors_note`) |
| `gpu.rs` | Graphics adapters (#216): `Gpu` (name, PCI address, vendor, driver, VRAM size, shared, VRAM used, load, power / limit), `parse_gpuinfo` (`===GPUINFO===`: sysfs `slot|vendor|device|driver|vram|lspci name` lines, macOS `system_profiler`), `parse_gpuload` (`===GPULOAD===`, amdgpu), `parse_nvidia_gpus` (`NVIDIA_EXTRA` fields), `windows_gpus` (WMI adapters + display class registry `qwMemorySize`), `graphics` (join by PCI address, else name), `not_a_gpu` (BMC / VM display devices dropped), text helpers |
| `login_log.rs` | Log info: read SSH logins from the systemd journal, parse `Accepted` lines |
| `secread.sh` | The read-only security script (#235-#240), one text for every mode: the first stdin line picks `live` / `slow` / `integrity` / `appscan` / `hunt` / `logs`, later lines are data (never run). Embedded in the collection script as `TPSEC` (`#@SECREAD@`) and installed as the helper of #236 |
| `security/mod.rs` | Security model: `Severity`, `Finding`, the check catalogue `CHECKS`, `Settings`, facts (`LiveSec`, `SlowSec`, `Integrity`, `AppScan`), `Accept`, `HostOpts`, `Stored`, `collect_block` / `job_script`, `mask` (secrets in lines) |
| `security/parse.rs` | `runs` (one per `===SECMETA===` … `===SECEND===`), `live`, `slow`, `integrity`, `appscan`, date helpers; fixtures in `tests/fixtures/security/` |
| `security/eval.rs` | The rules: `evaluate(Input) → Vec<Finding>` (exposed services, mail queue, audits, processes, connections, hardening, sudo rules, baseline diff, IOC matches, application outcomes, application end of support), `approve_all_items`, `cpu_keys`, `public_ip` |
| `security/baseline.rs` | The approved state (#237): `Entry` (startup file / line), `Item` (`file|`, `line|`, `key|`, `dest|`, `web|`, `page|`), `Baseline` with `diff` / `approve`, `items` of a host's facts |
| `security/helper.rs` | The security read helper (#236): `setup_script` / `remove_script` (user-opened terminal), `sudoers_lines`, `expected_sha`, `KNOWN_OLD`, `problems` (changed helper, owner / mode, extra sudo lines), `gzip` |
| `security/ioc.rs` | IOC list (#238): `Ioc`, `IocKind`, `validate`, `detect`, matching, import (CSV / text / STIX 2.1), export, `hunt_data`, `parse_hunt` |
| `security/profiles.rs` + `advisories.toml` | Application rules (#240): `Rule`, `parse` / `merged` (shipped + `security_rules.toml`), `applies` (profile, version, switch), `data_lines` (unit-separated), `outcomes` (active / running copy / template) |
| `certs.rs` | Certificates (#233, #234): parse `secread.sh certs` (live probes with SNI / STARTTLS, files, NPM proxy hosts), `Kind`, `CertSettings`, `HostCertOpts`, `evaluate` (expiry by kind, name, chain, ports disagree, renewed but not deployed, files not served) |
| `secret.rs` | `Secret` (#301): passwords, passphrases and tokens; `***` in debug output, wiped from memory on drop |
| `seclog.rs` | Security events of Log info (#239): `read` (SSH, mail, suite audit log, web access, fail2ban lines → `Event`s), `line_time`, rules (spray, success after failures, burst, injection, unknown pages), `summary`, `page_items` |

### Actions on hosts (user-started only)

| Module | What it does |
|---|---|
| `docker_actions.rs` | Docker / compose command lines and the terminal script that shows, confirms and runs them; read-only "How it runs" |
| `authorized_keys.rs` | List, validate, add and revoke public keys in `~/.ssh/authorized_keys`; lockout guard |
| `bmc_setup.sh` | Interactive BMC (`ipmitool`) setup in a user-opened terminal |
| `security/helper.rs` | Set up / remove the read-only security helper in a user-opened terminal (#236); `collector::security_helper_args` sends it gzip + base64 |
| `rdp.rs` | Remote Desktop settings, `.rdp` render / parse, `xfreerdp` arguments |

### Files, databases, Portainer

| Module | What it does |
|---|---|
| `files/` | Typed errors the app acts on (`error.rs`, #300: `FileError`), own SFTP v3 client (`sftp.rs`), `scp -O` fallback, rsync, transfer planning and copying via `.telepad-part` (`transfer.rs`; #256: pause, going on with a part, small files over several connections, Keep both), file operations (`ops.rs`), the editor's load / save (`edit.rs`), text helpers incl. regex find / replace and encodings (`text.rs`, `charset.rs`, #203), syntax lexer (`syntax.rs`), directory compare and sync (`compare.rs`), folder views, kinds of files and thumbnails (`view.rs`, #260), archives (`archive.rs`, #258: zip / tar / tar.gz by content, safe extraction plan, extract and compress through any `Remote`), folder sizes and disk use (`usage.rs`, #259), file checksums (`checksum.rs`, #259), the shared read-only host runner (`shell.rs`), search below a folder (`search.rs`, #253: the query language, a walk of this computer, and one fixed read-only `sh` script for a host whose search text travels in quoted here-documents) |
| `db/` | Database browser: `JobError` for exports and dumps (#300), detect databases on a host (`detect.rs`), `ssh -N -L` tunnels (`tunnel.rs`), MySQL / PostgreSQL sessions (`client.rs`), SQL quoting, statement split incl. MySQL `DELIMITER` (#243) and `/*!…*/`, resumable `Splitter` (#244), and checks (`sql.rs`), DDL (`ddl.rs`), passwords in the OS store (`secret.rs`), export / import CSV, SQL, Excel incl. gzip / zip (`io.rs`), gzip / zip writing and reading with size / ratio caps (`compress.rs`, #244), whole-database dump (`dump.rs`: `DumpSpec`, `Out` writer, `run`, #244), Run SQL file (`restore.rs`: `plan`, `run`, #244) |
| `portainer.rs` | Portainer API client over an SSH tunnel: own HTTP/1.1 client, TLS via `rustls` with a pinned certificate, token in the OS password store, parsers, stack and container actions |
| `table_export.rs` | Table exports: CSV, JSON, Excel (`rust_xlsxwriter`), PDF (`pdf-writer` + `ttf-parser`, fonts passed in by the caller) |

### Keys, updates, platform

| Module | What it does |
|---|---|
| `local_keys.rs` | My keys: scan `~/.ssh`, detect and load many private key formats (OpenSSH, PuTTY PPK v2 / v3, PKCS#1 / #8, SEC1, PKCS#12, JWK, OpenPGP), convert, generate with `ssh-keygen` |
| `update.rs` | Self-update from GitHub releases: check, download, SHA-256 verify, replace both executables, relaunch |
| `platform.rs` | ssh binary lookup, hidden console, open terminal / RDP / URL / folder, ping, owner-only file permissions, Windows Credential Manager |

## How the other crates use it

- **[telepad-app](telepad-app.md)** only uses its *types* (`HostEntry`, `HostReport`,
  `collector::Job`, `db::DbTarget`, `files::Entry`, …) and pure functions (validation, SQL
  building, filters). It never calls the I/O functions — it returns an `Effect` instead.
- **[telepad-runtime](telepad-runtime.md)** calls the I/O functions on threads and
  turns the results into `Msg`s.
- **[telepad-check](telepad-check.md)** calls the same functions directly and prints.

A typical call chain, collecting one host:

```
telepad-app  update(Msg::Tick)        → Effect::Collect(jobs)
telepad-runtime  dispatch             → collector::Collector::enqueue(jobs)  (worker pool)
telepad-core collector                → ssh … sh -s < script.sh → parse::* → HostReport
telepad-runtime  frame()              ← collector::Update            → Msg::Collected
telepad-app  update(Msg::Collected)   → model.hosts[alias].report = …
```

## Adding to telepad-core

- **New metric:** a new section in `script.sh` (POSIX `sh`, BusyBox-safe, every command
  guarded, `LC_ALL=C`), a parser in `parse.rs`, a fixture test, a field in `model.rs`.
- **New SQLite column or table:** bump `SCHEMA_VERSION` in `store.rs` and migrate from the old
  `user_version`; bump `MIN_COMPATIBLE_SCHEMA` only when older builds would misread the file.
- **New OS call:** a function in `platform.rs` with an implementation per `#[cfg(target_os)]`.
- **New outside library:** add it to `Cargo.toml` and describe it in
  [DEPENDENCIES.md](../DEPENDENCIES.md).

## Tests

| Kind | Where |
|---|---|
| Parsers | `parse.rs`, `cluster.rs`, `portainer.rs`, `login_log.rs` against `tests/fixtures/` |
| Pure helpers | `#[cfg(test)] mod tests` next to the code (SQL quoting, key formats, config rendering, schema migration on a temp file, …) |
| Live (skipped unless the variable is set) | `TELEPAD_TEST_SSH` (`tests/sshd` lab image), `TELEPAD_TEST_MYSQL`, `TELEPAD_TEST_PG`, `TELEPAD_TEST_KEYGEN`, `TELEPAD_TEST_PPK_DIR`, `TELEPAD_TEST_PUTTYGEN`, `TELEPAD_TEST_GPG` |

Some key-format crates are slow unoptimised; the workspace `Cargo.toml` builds them with
`opt-level = 3` even in debug so the tests stay fast.
