# AGENTS.md — Telepad

Guidance for contributors and coding agents. Telepad is a local (not web-based)
infrastructure monitor written in Rust. Hosts live in a SQLite file (`telepad.db`,
first filled from an OpenSSH `config`); it logs in to each host with the system
OpenSSH client and the IdentityFile from that config, runs a read-only POSIX `sh`
script, and shows OS, CPU, memory, disks, sensors, IP addresses, listening ports and
Docker containers (with container IPs and ports) in a desktop window. Each host has
a button that opens an interactive SSH session in a terminal (or RDP for
Windows hosts without SSH).

## Repository

remote: https://github.com/yohannaftali/telepad
platform: GitHub
default branch: `main`

## Platforms

| Platform | Status |
|---|---|
| Windows 10/11 x86_64 | **first target** — build, test and release here first |
| macOS aarch64 / x86_64 | released as `.dmg` (Telepad.app, ad-hoc signed, not notarized) and portable zip; CI; terminal launch via Terminal.app (less tested) |
| Linux x86_64 / aarch64 | released (built on Ubuntu 22.04, glibc 2.35+); CI; terminal launch via common emulators (less tested) |

## Architecture

Cargo workspace, six crates. Arrows are the only allowed dependencies (a crate may also use those further along):

```
telepad-gui ──► telepad-runtime ──► telepad-app ──► telepad-domain
     │                 │                                  ▲
     └─────────────────┴──► telepad-core ─────────────────┤
                                 ▲                        │
                           telepad-check ─────────────────┘
```

| Crate | Role | May depend on |
|---|---|---|
| `crates/telepad-domain` | Values, rules and parsers of what hosts print (#302) | libraries that only compute; **no I/O, no JSON / TOML, no clock** (`tests/boundary.rs`) |
| `crates/telepad-core` | The I/O of the domain: inventory database, ssh collection, files, databases, platform, self-update | `telepad-domain` + its own deps; **no GUI** |
| `crates/telepad-app` | Model–View–Update: `State`, `Msg`, `Effect`, `update()` | `telepad-domain` only; **no GUI, no I/O** |
| `crates/telepad-runtime` | Runs the effects, for any window (`trait Window`, #274) | domain, core, app, rfd, raw-window-handle, arboard; **no GUI toolkit** |
| `crates/telepad-gui` | the GPUI window → binary `telepad` | core, app, runtime, gpui-kit |
| `crates/telepad-check` | Headless CLI → binary `telepad-check` | core only |

### telepad-domain

No file, process, network, database, clock or environment, and no JSON / TOML text; the time and the
home folder are parameters. `tests/boundary.rs` checks this for it and for `telepad-app`.

| Path | Role |
|---|---|
| `src/alias.rs` | `Alias` (#302): a host's name, made only from safe text (`parse()` / `TryFrom` → `BadAlias`); `Alias::this_computer()` = `LOCAL_ALIAS`, the one name text cannot give. `HostEntry::alias` is one; `Inventory::refused` names the hosts of an import that have none, `Store::checked_hosts` the database rows, `ImportSummary::removed` what a Replace deletes, those rows included (#318). `HostEntry` has no `Default`: `new(Alias)` or `local()` |
| `src/config.rs`, `src/config_bundle.rs`, `src/hostsync.rs`, `src/store.rs`, `src/prefs.rs`, `src/strategy.rs`, `src/history.rs` | The inventory, settings, workspaces, strategy and log entries as values; parsing / rendering an ssh config; checks and previews |
| `src/collector.rs`, `src/parse.rs`, `src/cluster.rs`, `src/login_log.rs`, `src/local.rs` | What a read covers (`Scope`), why it failed (`ReadError`), and the parsers of the script's sections (`parse_report` takes the reader of Swarm's JSON lines as a parameter) |
| `src/macos.rs` | A Mac's system facts (#306): `apply` reads `===MACOS===` (only on Darwin, printed in the daily part: `sw_vers`, processor, cores by kind `CoreKind`; and in the live part: boot time, load, `vm_stat` memory, swap, `top` CPU use) into the fields the `/proc` sections leave empty; `HostReport::cpu_text`; CI's macOS job reads the runner |
| `src/gpu.rs` | Graphics adapters (#216): `Gpu`, `parse_gpuinfo` (`===GPUINFO===`, daily tier: sysfs drm cards + `lspci`, macOS `system_profiler`; kept in `StaticFacts::gpus`), `parse_gpuload` (`===GPULOAD===`, live: amdgpu VRAM used / busy %), `parse_nvidia_gpus` (`NVIDIA_EXTRA`: bus id, driver, memory, load, power limit; script falls back to the #193 query), `windows_gpus` (WMI `Win32_VideoController` + display class registry `HardwareInformation.qwMemorySize`, never `AdapterRAM`), `graphics` → `HostReport::graphics()` (adapters `gpus` joined with this round's `gpu_live`), `not_a_gpu` (BMC / VM display devices) |
| `src/eol.rs` | End-of-support dates per distribution release + date arithmetic (update when vendors publish new releases) |
| `src/model.rs` | Report data types (serde `Serialize`) and formatting helpers |
| `src/secret.rs` | `Secret` (#301): passwords, passphrases and tokens; masked `Debug`, wiped on drop |
| `src/seclog.rs` | Security events of Log info (#239): SSH / mail / suite audit / web access / fail2ban lines → `Event`s, rules (spray, success after failures, burst, injection with IOC candidates, unknown script pages), `summary`, `page_items` |
| `src/certs.rs` | Certificates (#233, #234): `Cert` (port / file, proto, SNI, place, verify, subject, issuer, serial, dates, SHA-256, SANs; `kind`, `covers`, `days_left`, `key`), `Kind` (Let's Encrypt / vendor / self-signed / private CA), `CertRead` (+ `NpmUse`), `parse` (`===SECCERTS===` of `secread.sh certs`, one 0x1f-separated line per certificate), `CertSettings` (21 / 30 / 7 days, `settings` `cert_settings`), `HostCertOpts` (extra ports / names / paths → data lines), `evaluate` → `Row` (expiry by kind, name, chain, ports disagree, renewed but not deployed, files not served / NPM not used; `Mark` expected / watch), `worst` |
| `src/secread.sh`, `src/security/` | The security script and everything that evaluates its answer (see the rows of the same name below) |
| `src/files/`, `src/db/` | File windows and database windows as values: listings, views, text, `markup` (#327: Markdown → `Block`s with source lines; `has_preview`; #328: `Look::math`, `Block::formula`, `latex` for `.tex`), syntax, charset, archive plans, compare; SQL quoting and splitting, DDL, engines and tables, plans of SQL files |
| `src/portainer.rs`, `src/docker_actions.rs`, `src/authorized_keys.rs`, `src/local_keys.rs`, `src/rdp.rs`, `src/table_export.rs`, `src/update.rs` | Values, checks and scripts of these features |
| `src/features.rs` | Windows' optional features (#333): `Feature` (`FeatureName`, `FeatureState`, `risk`), `FeatureChange`, `change_result` → `Changed` / `ChangeError`; `HostReport::features` / `features_error` |
| `src/programs.rs` | Uninstalling a program of this computer (#332): `UNINSTALL_KEYS`, `uninstall_command` (`UninstallEntry` → `UninstallCommand` or `NoUninstall`), `RunError`; `model::App::key` / `blocked` |
| `src/release_sign.rs`, `src/keys/*.pub` | Signed releases (#316): `signed_sha256` (minisign signature of `SHA256SUMS` by one of the two `RELEASE_KEYS` → hash of a file), `SignError` |
| `src/shell.rs` | `shell_quote`, `base64` |

### telepad-core

Where `telepad-domain` has a module of the same name, the types, rules and parsers named below are
there and passed on by `pub use telepad_domain::<module>::*`; what reads, writes, runs or connects, and
everything that is JSON or TOML text (`src/json.rs`: values kept as JSON in a database column), is here.

| Path | Role |
|---|---|
| `src/lib.rs` | Workspace: find `config` / `telepad.db`, first-run import, `.env` fallback key, `open_ssh_alias` |
| `src/config.rs` | OpenSSH config import/export: hosts (alias, HostName, User, Port, IdentityFile, description, other options, not-monitored tag, RDP-only tag, `# telepad: group` / `# telepad: cluster` tags (#144, #145); `SetKind`, `HostSet`, `check_set_name`) + global `Host *`/`Match` text; renders the file `ssh -F` reads |
| `src/store.rs` | SQLite inventory (`rusqlite`, bundled): `hosts` (incl. `grp` / `cluster` names, #144 / #145) + `settings` + `db_connections` (saved database connections, no passwords) + `host_sets` (kind, name, description, position; schema 5: `sets` / `save_set` (rename moves hosts) / `delete_set` / `order_sets` / `assign_set`) + `cert_hosts` (schema 8, #233) + security tables (schema 7, #235-#240: `sec_accepts`, `iocs`, `sec_hosts`; `security`, `save_accept`, `save_iocs`, `save_sec_host`) + `portainers` (name, alias → `hosts` ON UPDATE / DELETE CASCADE, port, https, fingerprint, position; schema 6, #171: `portainers` / `save_portainer` / `delete_portainer` / `pin_portainer`; JSON `portainers`, never a token) tables, `PRAGMA user_version` schema version + `schema_meta.min_compatible` (#180: `check_newer_schema` read-only first, `NewerSchema` error, compatible newer files open untouched, `newer_schema()`), transactional import (Merge/Replace; Replace deletes only hosts missing from the import), `parse_pasted` (pasted config / JSON / `[alias] [user@]host[:port]` lines), JSON + OpenSSH export, generated `telepad.ssh_config` (atomic write) |
| `src/collector.rs` | Runs `ssh -F <config> -T -o BatchMode=yes ... <alias> sh -s` with `script.sh` on stdin; `Scope` (which tiers, ping first for hosts without ping reply; intervals from `strategy::Strategy`, #122) and `carry_over` of skipped facts; timeouts; bounded worker pool; sends `Update`s over a channel; RDP-only hosts get ping + TCP probe; `run_security_job` (#237-#240 jobs, own time limits) and `security_helper_args` (#236, gzip + base64); `reach` (#125: ping, else a TCP connect to the SSH port → `Reach`; `Indirect` for `ProxyJump` / `ProxyCommand` hosts) after a failed SSH attempt, in the ping-first path and (down hosts only, `PingJob::port`) in the ping round; `ReadError` (#303: `ReadErrorKind` with its short `label` + text, from `ssh_error`; `Silent` → `Unreachable`), also in `HostState::error` |
| `src/script.sh` | Remote read-only collection script, `===SECTION===` markers; tiers `TP_STATIC` (daily by default) / `TP_SLOW` (6 h by default) switched by `collector::Scope`, live sections every round; pending updates only from the local package cache (never `apt-get update`); `#@SECREAD@` is replaced by the security read (`security::collect_block`, #235) |
| `src/bmc_setup.sh` | Interactive, user-started BMC (`ipmitool`) setup — see Conventions |
| `src/parse.rs` | Pure parsers for each section, unit-tested against `telepad-domain/tests/fixtures/`; `parse_nvidia` (#193: `===NVIDIA===` → temperature / `FanPercent` / `Power` per GPU; reads #216's extended lines too), macOS `sensors_note` (`MACOS_SENSORS`) |
| `src/caught.rs` | `caught` (#315): a panic of work on a worker thread becomes its error; used by the collector workers and every runtime thread that answers. `tests/damaged.rs`: all parsers on damaged fixtures (add a new parser there) |
| `src/authorized_keys.rs` | Authorized keys page backend: read-only `list` / `list_all` of `~/.ssh/authorized_keys` → `HostKeys` (`AuthKey`: line, options, key, supported, group from the `#` line above; login fingerprints), `parse_authorized_keys`, validate a pasted key (type, base64, embedded type), SHA256 fingerprint, add/revoke script for `~/.ssh/authorized_keys` (Add into a group: `INSERT_AWK`, `check_group`), lockout guard (`login_keys`, public key from the private key when no `.pub` exists, #126), parallel `apply_all` |
| `src/db/` | Database browser (#52–#54; `JobError` (#300: export / dump `NoFile`, `Cancelled`, `Other`); #244: `compress` (gzip / zip `Sink`, `read` by content with size / zip-bomb caps), `dump` (`DumpSpec`, `Out` writer, `run`: whole-database dump, MySQL `DELIMITER ;;` routines, PostgreSQL catalog DDL), `restore` (`plan`: kinds / dangers / switches / unsupported client commands and `COPY` data, `run`: stop or go on, PostgreSQL one transaction with savepoints); `sql::Splitter` resumable, MySQL `/*!…*/` kept): `detect` (DB containers / host listeners → `DbTarget`, user from container env), `tunnel` (`ssh -N -L`, closed on drop and by `close_all` on exit), `client` (`Session`: MySQL `mysql` / PostgreSQL `postgres` drivers, metadata, pages, queries, transactional row edits, DDL, cancel; live tests via `TELEPAD_TEST_MYSQL` / `TELEPAD_TEST_PG`), `sql` (quoting, statement split incl. MySQL `DELIMITER` #243, danger / read-only checks, row SQL), `ddl` (structure editor SQL), `secret` (OS password store), `io` (#139: `Exporter` CSV / SQL / `.xlsx` via `.telepad-part`, `read_import` CSV / Excel (`calamine`) / SQL INSERTs only, `auto_map`, `import_statements`); `sql::filter_condition` / `data_where` / `count_rows` (#138 filter row, wtbapp rules); `Session::count`, `Session::import` (one transaction, error names the row) |
| `src/files/` | File window (#62; `error::FileError` (#300: what a plan, a copy or an extraction failed with, `after(cancel, text)`); `transfer::Remote` trait: `Sftp` or `ThisComputer` for My Computer #129; `transfer::Options` = Transfer settings #131: `TransferMode` Default / Text / Binary, `convert_eol`, `newer_only`, `exclude` globs; `compare` #131: `compare` (Diff per name), `sync_plan` (`SyncRequest` → `SyncPlan`), `line_marks`): `sftp` (own SFTP v3 client over `ssh -s <alias> sftp`: list, stat, `space` (#250: `statvfs@openssh.com`; this computer: `local_space`), pipelined download / upload, mkdir, rename, remove, setstat), `fallback` (hosts without SFTP: `sh` listing + `scp -O`), `rsync` (availability check, `-e ssh` args with `--protect-args`, dry run; #314: `run` stops with the cancel flag through `platform::stop_process`), `archive` (#258: `detect` by content (zip / tar / tar.gz), `index` → `Index` / `Item`, `entries_at` (a folder inside, made-up parents), `plan` (`safe_parts`, links / devices / names refused, `MAX_RATIO`, `MAX_TOTAL`) → `Plan`, `extract` into any `Remote` via `.telepad-part` (`Capped`, `Decision`, `FileError::NeedPassword` / `WrongPassword`, `password_ok`), `compress` zip / tar.gz from any `Remote` (links skipped)), `shell` (#253 / #259: `run` one read-only `sh` over ssh line by line with cancel / time limit, `heredoc` values as data, `SLOW` = `nice` / `timeout`), `usage` (#259: `Node` tree largest first (`FILES_KEPT`, `rest`), `Scan` (`partial`), `local`, `remote` (`find -xdev` + `stat`, denied folders from stderr; `None` → `over_sftp`)), `checksum` (#259: `Sums` (`check` expected), `Hasher` SHA-256 + MD5, `local`, `remote` (`sha256sum` / `md5sum`; `None` → read over SFTP); #256: `verify` / `verify_text` / `remote_many` (one script for many paths), `DIFFERS`), `search` (#253: `Query::parse` (words, `*` / `?`, `type:` / `ext:` / `size:` / `dm:` / `file:` / `folder:` / `content:`), `local` walk (no links, one file system, binary / big counted), `script` = one fixed read-only `sh` (values in quoted here-documents, `find -xdev`, `nice`, `timeout`) + `remote` / `parse_line`, `MAX_HITS`, `TIME_LIMIT`), `view` (#260: `Look` (mode, icon size, sort `Column`, `GroupBy`, hidden columns), `Views` per computer inside `Places` (`look` = nearest folder above, `set`, `reset`, `FOLDERS_MAX`), `FileType`, `group_of`, `thumb` / `thumb_limit`), `formula` (#328: TeX → pixels via `latex-rust` + `resvg`, `Ink`, `Drawn`, limits), `preview` (#252: `kind_of`, `limit` / `too_big`, `build` → `Shown`: text with charset, Markdown, pictures via `image` / `resvg` (size checked before decoding, nothing loaded from outside), zip / tar lists, `folder`), `batch` (#257: `Rules`, `preview` → `Line` + `State`, `rename_all`: chains, rings through a temporary name, taken back when a step fails), `undo` (#255: `Change` per operation in `ops::Report::changes`, `apply` undo / redo after a look at each item), `trash` (#255: this computer's Recycle Bin, the only user of the `trash` crate), `between` (#254: `Job`, `plan`, `run` → `Outcome`: copy / move between any two `Remote`s, rename inside one file system), `places` (#249: `Places` = favorites + visited folders, JSON), `transfer` (`plan`: recursive walk + existing files + `Item::part`, `run` / `run_many` (#256: `Control` cancel / pause, small files (`SMALL`) over up to `Options::parallel()` connections from an `Opener`, `Item::resume` goes on with a part via `put_at` / `get_from`; a failed file keeps its part, a cancelled one does not), `Decision` incl. `KeepBoth` (`free_name`, `Event::Wrote`): copy via `.telepad-part`, keep mtime), `ops` (#63: `Fs` trait for `LocalFs` / `Sftp`, `check_name`, new folder / file, rename, recursive delete / chmod / measure, `dir_mode` / `file_mode`), `edit` (#64: read / save with `Stamp` check, `.telepad-part`, links followed), `text` (#64: decode / encode keeping CRLF / BOM, find / replace incl. regex, go to line, indent; #203: `Doc::charset` / `guessed`, `decode_with`, `Format`, `encode_as`), `charset` (#203: `Charset` UTF-8 / UTF-16 LE / BE / ISO-8859-1 by hand, others via `encoding_rs`; `encode` lists characters it cannot store, never replaces), `syntax` (#64: language by name / `#!`, line lexer → `Tok` spans); `text::Indent` / `convert_indent` (#182), local listing helpers; live tests via `TELEPAD_TEST_SSH` (`tests/sshd/` lab image) |
| `src/docker_actions.rs` | Docker/compose action commands + terminal script (show, confirm, run), read-only "How it runs" (`docker inspect` → `docker run`, compose files, secrets masked) |
| `src/cluster.rs` | Docker Swarm (managers) and Kubernetes (kubectl / k3s / microk8s) model + parsers for `===SWARM===` / `===KUBE===`; cluster key so several managers show one cluster |
| `src/hostsync.rs` | Host Management (#58): block-preserving OpenSSH config model (`ConfigFile`: managed single-alias blocks vs kept text), `compare` (rows by alias), `apply` (upsert / delete blocks, new hosts before `Host *` / `Match`), `line_diff`, `write` (only if unchanged since loading; timestamped `.bak`, atomic, permissions kept) |
| `src/update.rs` | Self-update: GitHub `releases/latest` over HTTPS (`ureq`), SemVer check, the signed list `SHA256SUMS` (#316) and the zip's SHA-256 in it, replace both exes (`self_replace`), relaunch |
| `src/platform.rs` | Everything OS-specific: ssh binary lookup, hidden console, open terminal / RDP / URL / folder, `notify` (#256, `notify-rust`), `open_file` / `reveal` (#252: never a program or script, `open_refused`), ping, owner-only files (`restrict_to_owner` by SID, `restrict_db_files`), Windows Credential Manager for RDP (#108: `CredWriteW` / `CredReadW` / `CredDeleteW` via `windows-sys` — with `storage_property` (#196: `IOCTL_STORAGE_QUERY_PROPERTY` on `\\.\PhysicalDrive<n>` opened without read / write access → drive name / temperature bytes) the only `unsafe` in the project, Windows only, password never read back) |
| `src/history.rs` | `history.db` (#100): transfer / file operation / SQL log `Entry` (kind, host, target, title, detail, outcome, rows, bytes, duration, method), `History::open` (trim to 90 days / 50 000 rows), `add`, `add_missing` (an import, all or none, #313), `list(Scope)`, `clear`, `mask_secrets` (password literals), `format_utc`, `to_csv`, `history_path` |
| `src/local_keys.rs` | My keys (#101): `scan` (~/.ssh + IdentityFile paths) / `inspect` → `LocalKey` (format, type, fingerprint, comment, passphrase, permission warning), `detect` / `load` (OpenSSH, PPK v2 / v3 incl. Argon2id / AES, PKCS#1, SEC1, PKCS#8 plain / encrypted, DER, PKCS#12, JWK, OpenPGP armoured / binary via `pgp` (#107)), `convert(Target)` incl. public-only, `unsupported` per key type, `generate` (ssh-keygen into a private folder, `protect` with the passphrase, move into place, never overwrite), `convert_file`; own RSA conversion (`to_rsa`: ssh-key 0.6.7's passes `p` twice); live checks `TELEPAD_TEST_KEYGEN`, `TELEPAD_TEST_PPK_DIR` (also writes `.asc` samples for GnuPG) / `TELEPAD_TEST_PUTTYGEN` / `TELEPAD_TEST_GPG` |
| `src/rdp.rs` | Remote Desktop settings (#102): `RdpSettings` (address, port, user / domain, `Screen`, multimon, colours, clipboard / drives / printers, `Audio`, admin, gateway, `AuthLevel`, autodetect, extra lines), `validate`, `render` (.rdp text) / `parse` (drops `password 51:b:`), `decode_file` / `encode_file` (UTF-16 LE BOM), `xfreerdp_args` |
| `src/strategy.rs` | `update.db` (#122; version 2: `sec_baseline`, `sec_jobs`, `approve`, `save_job`, `rename_security`, `load_security`, #237): `Strategy` (paused, `Every` on / seconds for ping, live, slow, static; SSH retry), `Check` (title, allowed `range`), `validate`, `human_secs`; `StaticFacts` / `SlowFacts` (`of` / `apply`, also used by `collector::Scope::carry_over`), `Facts`, `SavedFacts` (with age); `UpdateDb` (`open`, `load(now)` → `Loaded`, `load_strategy` / `save_strategy`, `save_facts` / `load_facts(now)`, `set_host_paused` / `paused_hosts`, `prune`), `strategy_path`, `PRAGMA user_version` |
| `src/login_log.rs` | Log info (#126): read-only `script` (identity, `$SSH_CLIENT`, ancestor pids, journal access probe, `journalctl -t sshd -t sshd-session --since -30d` `Accepted` lines capped at `LIMIT`, plus `authorized_keys::list_script`), `parse` / `parse_line` (short-iso times incl. `+07:00`, publickey / password / keyboard-interactive / certificates, IPv6) → `LoginLog` (`JournalAccess`, `this_session`: the key sshd accepted for this read, `own` keys), `read`, `register_script` / `unregister_script` / `terminal_args` (exact sudo command after Enter) |
| `src/local.rs` | My Computer (#129): `collect(slow)` this computer without SSH (#211: `local/security.rs` → `HostReport::security` (Defender / Security Center WMI, firewall + SmartScreen registry) every read, `maintenance.updates` / `last_update` (Windows Update offline search) and `HostReport::apps` (Uninstall keys) only when `slow`, kept by `keep_slow`; app: `Model::local_slow`, `Effect::CollectLocal { slow }`, `FlagKind::Security`) (Windows: `sysinfo`, `netstat -ano` → `parse_netstat`, sensors in `local/sensors.rs` (#193: `nvidia-smi` → `parse::parse_nvidia`, #196: drive temperatures `Disk <n>` via `platform::storage_property` when Windows gives them to a normal user, AMD ADLX not used (its SDK licence is incompatible with this MIT / Apache project, owner decision on #196), LibreHardwareMonitor WMI `root\LibreHardwareMonitor` via `wmi` only if it happens to run — never suggested (owner decision on #193), `sysinfo` thermal zone fallback, `merge` drops duplicate NVIDIA rows, `ZoneProbe` → `sensors_note`; #216: `sensors::read` also returns `gpu_live`, `sensors::adapters` (slow tier, kept by `keep_slow`)), `reg query` reboot pending, `docker` / `podman` CLI in the remote script's formats → `parse::parse_docker`; Docker's network / mount lines from `ps` + one `network inspect` via `docker_net_lines` (#198: Docker Desktop's `inspect` of a running container takes ~0.5 s; Podman keeps `inspect`); Linux / macOS: `script.sh` via local `sh -s`), `db_targets` (127.0.0.1 only), `open_terminal` (`platform::open_local_shell`) |
| `src/table_export.rs` | Table exports (#153): `TableData` (title, columns, rows as text), `Format` (CSV / Excel / PDF / JSON), `to_csv` (BOM, formulas defused as #111), `to_json` (objects in column order, repeated names numbered), `to_xlsx` (`rust_xlsxwriter`: bold frozen header, autofilter, plain numbers only), `pdf::to_pdf` (`pdf-writer` + `ttf-parser`: A4 / landscape, header per page, embedded TrueType fonts with ToUnicode, per-character font fallback), `render`, `write` (via `.telepad-part`), `file_name`, `PDF_ASK_ABOVE` |
| `src/portainer.rs` | Portainers (#171; changes #173: `Conn` (tunnel + token) with `stack` (`StackDetail` + compose file), `stack_containers` (`StackContainer`, Docker proxy, `containers_path`), `act(Action)` (`Action::StackStart` / `StackStop` / `StackDelete` / `Container { op: ContainerOp }`, `request()` = method + path), `update_stack(StackUpdate, expect UpdateDate)` → `ReadError::Changed`; `stack_locked`; `Stack::state` incl. deploying / error): `Portainer` (name, alias, port, https, pinned `fingerprint`), `check_name`, tokens in the OS password store (`load_token` / `save_token` / `forget_token`, service "Telepad Portainer"), `read` (tunnel via `db::tunnel`, own HTTP/1.1 `GET` client, TLS via `rustls` with a trust-on-first-use `Pin` verifier → `ReadResult` with the certificate seen), `parse_status` / `parse_endpoints` / `parse_stacks` (fixtures in `tests/fixtures/portainer/`, stack `Env` never read), `version_ok` (`MIN_VERSION` 2.11.0), `ReadError`, `env_host` (environment → Telepad host), `env_url` / `stack_url` |
| `src/config_bundle.rs` | Config page (#226): `Paths` (`for_db`), `TelepadConfig` JSON (`format` `telepad/config`, `VERSION`: inventory, settings (not `ui_workspace` / `global_ssh`), db connections, workspaces, strategy + paused hosts, `.env` `SSH_IDENTITY_FILE`), `collect`, `parse` / `validate` (`Problem` with line), `preview` → `AreaChange`, `apply_store` (inventory import + `Store::apply_config_tables` + `.env`), `merge_workspaces` / `merge_paused`, `after_import_notes`, `files` → `ConfigFile`, `backup` (`VACUUM INTO` `.telepad-<stamp>.bak`, owner-only), `export_zip` / `read_zip` (`manifest.json`, `config.json`, `history.json`; via `.telepad-part`; 64 MiB per entry), `export_headless`; never a password, token or key |
| `src/secread.sh` | Read-only security script (#235-#240), all modes (`live` / `slow` / `integrity` / `appscan` / `hunt` / `logs` / `certs` (#233, #234) from the first stdin line, data lines after it, never run); embedded in `script.sh` at `#@SECREAD@` as `TPSEC`, and installed as the helper of #236 |
| `src/security/` | Security page core (#235-#240): `mod.rs` (`Severity`, `Finding`, `CHECKS`, `Settings`, `LiveSec` / `SlowSec` / `Integrity` / `AppScan`, `Accept`, `HostOpts`, `Stored`, `collect_block`, `job_script`, `mask`), `parse.rs` (`runs`, `live`, `slow`, `integrity`, `appscan`), `eval.rs` (`evaluate`: the rules), `baseline.rs` (approved state #237: `Entry`, `Item`, `Baseline`), `helper.rs` (#236: `setup_script` / `remove_script`, `sudoers_lines`, `expected_sha`, `KNOWN_OLD` — add the old hash whenever `secread.sh` changes —, `problems`, `gzip`), `ioc.rs` (#238: `Ioc`, validate, import CSV / text / STIX, export, `hunt_data`, `parse_hunt`), `profiles.rs` + `advisories.toml` (#240: application rules, local `security_rules.toml`, `outcomes`); fixtures in `tests/fixtures/security/` |
| `src/prefs.rs` | `preference.db` (#94): named workspaces (`WorkspacePrefs`: `<own>` layout, custom (label, layout), `Current`), `check_label`, `prefs_path`, one-time `import_legacy` of `ui_workspace`, `PRAGMA user_version` |

### telepad-app (Model–View–Update)

| Path | Role |
|---|---|
| `src/state.rs` | `State { model: Model, drafts: Drafts }` (drafts include the overview `Sort` and the `KeysDraft` of the Authorized keys page (tab, server, open key), model the `KeyRun` results, `auth_keys` (`AkHost` per alias), `key_holders` and the `Workspace` `ws`), `OverviewPage`, `HostState` (+ `scope_at(now, &Strategy)`: which tiers are on and due; `Seen` times that may predate this run; `known` facts from `update.db`; ping result / misses), `StrategyDraft`, `Editor`, `ImportDialog`, `UpdateState`, `matches_filter` |
| `src/msg.rs` | `Msg` (user intents + results of effects) and `Effect` (work for the runtime) |
| `src/table.rs` | Overview order: `Sort`/`SortKey` (incl. `Group` / `Cluster`, #157), `overview_rows` (filter + stable sort); `drop_index` / `can_reorder` (drag to reorder); `docker_stacks` (Docker overview by stack); `cluster_rows` (Kubernetes / Swarm pages); host list `host_list_groups`, `worst_usage`; `fullest_disk`, `hottest` |
| `src/update.rs` | `update(&mut State, Msg, now) -> Vec<Effect>` — the only place the model changes |
| `src/hostsync.rs` | Host Management window: `HostSync` (model: file, pending per side, conflicts, rows, preview), `HostSyncDraft` (filter, selection, `HostForm`), `HsMsg` / `HsEffect`, `update`, `refresh` |
| `src/tests_hostsync.rs` | Behaviour tests for Host Management |
| `src/db.rs` | Database windows: `DbSession` (model), `DbDraft` (form fields), `DbMsg` / `DbEffect` / `DbJob`, `update` for them, `post_statements` (grid edits → SQL) |
| `src/db_dump.rs` | #244: Export database (`DumpForm`, `dump_tables`), Run SQL file (`SqlFile`, `SqlText`, `RunFileView`; typed name, Read-only refused), zip entry chooser (`ZipChoice`, `ZipFor`), `busy`; handled from `db::update` |
| `src/tests.rs` | Behaviour tests for `update()` (no GUI, no database, no network) |
| `src/files.rs` | File windows: `FileSession` (model: panes, transfers, overwrite question, operation `Dialog`, `op_errors`), `FileDraft` (paths, filters, selection, rsync toggle, dialog name / mode; #250 keyboard: `cursor`, `move_cursor(Move)`, `type_to`, `invert`, `open_target`), `Pane::status_text` / `space` (`FmMsg::Space`); #249: `Pane::back` / `forward` (`FmMsg::Go`), `crumbs`, `place_key`, #254: `Clip` (`Model::file_clip`), `Relocate` → `Transfer::between`, `FmEffect::PlanBetween` / `RunBetween`, #252: `Preview` / `PvState` (`FileSession::preview`, `FmMsg::PreviewOpen` / `Previewed`, `FmEffect::Preview` → runtime preview worker per window with its own SFTP connection, the latest asked for wins), `FileDraft::preview_due` (pane delay); #251: `PaneTab` / `TabView` (`FileSession::tabs` / `shown`, hidden tabs keep their `Pane`; `listing` queue routes `Listed` to its tab), `SavedTab` (layout tokens after the two folders), `ShelfItem` (`Model::file_shelf`, `FmMsg::ShelfCopy` → one `Relocate` per computer), #260: `Pane::look` / `rev` (bump `rev` whenever `entries` or `sizes` change), `FmMsg::Look` / `LookReset` / `ThumbsOn` / `ThumbsWant` / `Thumb`, `Thumbs` (`THUMBS_MAX`), `thumbs_blocked` / `thumbs_on`, `FileDraft::line` / `folded`, runtime `ThumbWorker` (one per window, the latest wish replaces the queue); #256: `TState::Queued` (`LARGE`, `start_queued`, `FmMsg::QueueMove`), `Ask` = every existing file (`AskRow` / `AskAll` / `AskStart`, one question at a time: `next_ask`), `Pause` / `PauseAll` (`pause_blocked`, `paused_at`), `RetryTransfer` (`Attempt`: answers, done, bad; `retry_blocked`), `Verified`, `FmEffect::Notify`; runtime `verify_copies`, `Extra` (`EXTRA_LOGINS` per window); #258: `Pane::archive` (`InArchive`) / `Pane::busy` (`Busy` = loading screen), `FileSession::extraction` (`Extraction`, `ExtractJob`, `ExtractTo`), `archive.rs` (`route` intercepts pane messages inside an archive, `blocked`, `confirm`, `ask_compress`), `DialogKind::Compress` / `ArchivePassword` / `ArchiveExisting`, runtime `archive_dir` (per window temp copies); #259: `Pane::sizes` (`FolderSize`, `FmMsg::CalcSizes` / `SizeDone`, cleared by a listing), `UsageView` (`FileSession::usage`, `FmMsg::UsageShow` / `UsageRun` / `UsageInto` / `UsageUp` / `UsageGo`), Properties `sums` (`FmMsg::Checksum` / `Checksummed`, `FileDraft::expected_sum`), runtime `scan_usage`; #253: `SearchView` (`FileSession::search`), `FmMsg::SearchShow` / `SearchRun` / `SearchFound` / `SearchDone` / `SearchGo` / `SearchEdit` / `SearchCopy` / `SearchShelf`, `FmEffect::Search` → runtime thread per window (cancel flag), `FileDraft::search_due` (this computer: while typing), #255: `Step`, `FileSession::undo` / `redo`, `FmMsg::Undo` / `Undone`, favorites (`Model::file_places`, `FmEffect::SavePlaces`), `FmMsg` / `FmEffect` / `FileOp`, `op_blocked`, `update` |
| `src/tests_files.rs` | Behaviour tests for the file windows |
| `src/editor.rs` | Editor of a file window (#64): `FileEditor` (tabs, active, unsaved question), `EdTab` (path, language, `view` = `EdView` Code / Preview / Split #327, line endings, `Stamp`, saved text, conflict; #203: `charset`, `guessed`, `format()` vs `saved_format` = unsaved, `EdMsg::SetEol` / `SaveWithEncoding` / `ReopenWithEncoding` + `reopen_ask`; `FmEffect::Load::charset`; #204: `OpenDialog` (`FileEditor::open`), `EdMsg::ShowOpen` / `Browse` / `Browsed` / `PickOpen` / `CloseOpen`, `FmEffect::Browse` → runtime `FileJob::Browse`, panes untouched; #205: `OpenMode` Open / SaveAs / Insert, `ShowSaveAs` / `SaveAsPath` (asks via `OpenDialog::replace`) / `SaveAsReplace` → `save_as` (tab renamed on `Saved`), `ShowInsert` → `Load::Insert` → `EdDraft::insert` applied at the cursor by the GUI), `EdDraft` (texts, find bar), `EdMsg`, `update` (open, save, conflict, close / unsaved) |
| `src/tests_editor.rs` | Behaviour tests for the editor |
| `src/tests_db.rs` | Behaviour tests for the database windows |
| `src/workspace.rs` | Main window workspace (#77, WinBox style): `Win` (page), `Group` (one inner window: tabs, rect, minimized / maximized), `Workspace` (`open` / `close`, `sync` with the sessions, `update(WsMsg)`, `save` / `restore` of a layout incl. `host:` / `files:` / `editor:` / `db:` session tabs (#99, `layout`, `pending`, `esc`), `open_windows` for the #92 picker), `WkMsg` (named workspaces #94: switch / add / save / delete; leave question #99: `LeaveYes` / `LeaveBack` / `AskQuit`, handled in `update.rs` with `leave_losses`), `tile_rects` / `stack_rects` (Arrange); snap layouts (#168): `Zone`, `SNAP_LAYOUTS`, `ZONE_MAX`, `zone_rect`, `edge_zone`, `WsMsg::Snap`, `Group::unsnap` |
| `src/tests_leave.rs` | Behaviour tests for #99 (windows reopened with a workspace, leave question, background transfers) |
| `src/tests_history.rs` | Behaviour tests for #100 (transfer / file operation / SQL log entries) |
| `src/tests_workspace.rs` | Behaviour tests for the workspace |
| `src/tests_keys.rs` | Behaviour tests for the Authorized keys page |
| `src/mykeys.rs` | My keys tab (#101): `MyKeys` (model), `MyKeysDraft` (selection, `GenForm`, `ConvertForm`; passphrases as `Secret`), `MkMsg` / `MkEffect`, `update`, `used_by` / `authorized_on` |
| `src/tests_mykeys.rs` | Behaviour tests for the My keys tab |
| `src/grid.rs` | Table state of the table component (#153): `TableState` (sort `(col, Dir)`, filter boxes, `Pager`; `click`, `filter_by`, `clear_filters`), `filter_match` (wtbapp rules, numbers with units via `value`), `natural` / `compare` (units, empty last), `view` (filter + stable sort), `data` (export rows), `TableMsg` (Export / Answer / Exported); value dropdown (#170): `distinct_values` (`VALUES_CAP`), `search_values`, `exact_filter`, `row_matches_except` |
| `src/tests_grid.rs` | Behaviour tests for #153 |
| `src/pager.rs` | Table pager (#138, #140, Senar / wtbapp style): `Pager` (page, typed rows per page — empty = 100, above 100 asks — `go(Go)`, `apply_page`, `record_info` "Record [a - b] of n"; continuous mode #152: `continuous`, `loaded`, `toggle`, `start_mode` (narrower than `NARROW` starts continuous), `more`, `wants_more` (auto-fill up to `FILL_MAX`), `size_label`); drawn by `widgets::pager_bar` (record info left, Rows per page / page buttons / ∞ toggle right); database grid appends via `DbMsg::DataMore` (`DataView::appending` / `exhausted`) |
| `src/logins.rs` | Log info pages (#126): `LoginSession` (model), `LoginDraft` (sort asc / desc / newest first, per-column filters, page, typed rows per page, show this PC's logins), `rows` (key names from `authorized_keys` / own keys / My keys, `Who`), `filter_match` (wtbapp rules), `page_range`, `LgMsg` / `LgEffect` (handled in `update.rs` `logins`, restored as `logins:<alias>`) |
| `src/tests_logins.rs` | Behaviour tests for #126 |
| `src/tests_strategy.rs` | Behaviour tests for #122 (pause, Update Strategy page, ping rounds, last known facts) |
| `src/local.rs` | Changes of My Computer (#332): `LocalWork` (`Model::local_work`: looking, `ask`, `running`, `ended` watched for 5 minutes), `LcMsg` / `LcEffect`, `update`; `local/features.rs` (#333): `FeatureWork` (`ask`, `running`, `note`, `restart`), `FtMsg` / `FtEffect` |
| `src/tests_local.rs` | Behaviour tests for #129 (My Computer page, local reads, local file and database windows) |
| `src/sets.rs` | Groups (#144) and clusters (#145): `SetPage` ("Hosts - [name]", `""` = Ungrouped / No cluster), `members`, `stats`, `SetForm`, `AddHosts`, `StMsg::MoveTo` (drag and drop, #160), `SetPage::parent` / `back_target` / `StMsg::Back` (#169), `SetsDraft` (incl. Hosts page `hosts_columns`, Group and Cluster by default; no "By group" since #157), `StMsg` / `StEffect`, `update` (restored as `group:<name>` / `cluster:<name>`) |
| `src/tests_sets.rs` | Behaviour tests for #144 / #145 (and #163 / #169: set links, Back) |
| `src/portainer.rs` | Portainers (#171; #173: `PtPage::stack` / `containers` / `busy`, `PtConfirm` + `needs_confirm`, `StackEditor` = the Stack page (#176: `StackTab` Containers / Editor, `containers`, `busy`, `stack` summary; `OpenStack`, `OpenStackFor` by host + name via `stack_refs`, `pt_pending_open`, chooser `PtDraft::choose`; actions carry an `Origin` page / stack) / `EditorDraft` (`Win::PtStack`; variables on `Win::PtVars`: `OpenVars`, `VarsFile` / `VarsPaste` through `portainer::parse_env_text` / `merge_env`, `PtEffect::PickEnvFile`), `var_changes`, `check_var_name`, `editor_dirty`, effects `Containers` / `Act` / `LoadStack` / `Update`): `PtRow` (registered `Portainer`, `PtStatus`, last good `Snapshot`, checked, reading), `PtPage` ("Portainer - [name]", chosen environment), `PtForm` / `PtDraft`, `PtMsg` / `PtEffect` (Save with an optional new token, Delete, Read through a host, Test, Pin), `update` (reads on open / Refresh only; first certificate pinned; restored as `portainer:<name>`), `suggestions` (hosts running `portainer/portainer` with the published port) |
| `src/tests_portainer.rs` | Behaviour tests for #171 |
| `src/config.rs` | Config page (#226): `ConfigPage` (files, `current`, `Pending` preview with `Source` Form / Json / Zip, `applying`, notes, backups, problems), `ConfigDraft` (`CfgTab`, JSON text + base, `Form` + base, with history), `Form::of` / `apply` (only changed fields), `CfgMsg` / `CfgEffect` (Load, Export, PickImport, Apply), `Applied`; handled in `update.rs` `config_msg` (reloads `UiPrefs` / update config, `SaveStrategy` / `SaveHostPaused` / `SavePrefs`, an imported current layout opens via `ask_leave` / `switch_to`); `Win::Config` (layout key `config`) |
| `src/tests_config.rs` | Behaviour tests for #226 |
| `src/security.rs` | Security page (#235-#240): `SecModel` (settings, accepts, IOCs, `HostOpts`, rules, baselines, `HostSec` per host: integrity / appscan results, running jobs, mail queue history, CPU streaks, log and hunt findings, `findings`, `seen`), `Hunt`, `SecDraft` / `SettingsForm`, `ScMsg` / `ScEffect`, `Job`; `refresh` (rules → findings → `HostState::security_flag`), `on_collected` (daily jobs with the daily tier), `renamed`, `restore`, `state_flags`, `hunt_hosts`; `Win::Security` (layout key `security`); Log info's Security events tab via `logins.rs` (`LogTab`, `EventsView`, `LgMsg::ReadEvents` / `EventsLoaded` / `ApprovePages`) |
| `src/tests_security.rs` | Behaviour tests for #235-#240 and #233 / #234 (certificates: `Job::Certs` with the slow tier, `SecModel::certs` / `cert_rows` / `cert_settings` / `cert_opts`, `refresh_certs` → `HostState::cert_flag` (`FlagKind::Certificate`), marks `CERT_EXPECTED` / `CERT_WATCH` as accept marks, `ScMsg::CertOpen` / `CertSettingsSave` / `CertHostSave`; `Win::Certificates`, layout key `certs`) |

### telepad-runtime

| Path | Role |
|---|---|
| `src/vault.rs` | `Vault` (#299): the OS password store (database passwords, Portainer tokens, Remote Desktop passwords) behind a trait, `OsVault` the real one, called only from worker threads; tests use a fake |
| `src/lib.rs` | `Window` (repaint, focused, copy_text, open_dialog, close, pdf_fonts: all it knows of the window), `Runtime` (start, `frame` (says whether the model may have changed, #296), `dispatch`, `run`: the quick effects and the way to the others), `background` / `spawn` (#315: first argument = the answer when the job panics) |
| `src/dialog.rs` | Native file dialogs (#337): `Runtime::pick` (kind, `rfd::AsyncFileDialog`, what follows the choice), `Dialog` (`over` its window, `open`), opened by the window through `Window::open_dialog`; the choice comes back in `frame`; a lost dialog counts as cancelled |
| `src/files.rs` | File windows: `run_files` (listings, transfers, search, archives, editor files) |
| `src/file_workers.rs` | Threads of a file window: browse worker (`FileJob`), thumbnails, previews, extra logins of a transfer, verify, disk use |
| `src/db.rs` | Database windows: `DbWorker`, `run_db`, one job after the other (`db_job`), exports, dumps, SQL files |
| `src/portainer.rs` | Portainer reads and changes, their log entries |
| `src/security.rs` | Security jobs, helper terminals, Hunts, certificates |
| `src/schedule.rs` | `update.db` (strategy, last known facts) and the ping rounds |
| `src/local.rs` | Changes of My Computer (#332, #333): one thread per uninstaller / feature change |
| `src/history_log.rs`, `src/workspaces.rs` | The writer threads of `history.db` and `preference.db` |
| `src/keys.rs`, `src/hostsync.rs`, `src/config_page.rs` | My keys and Log info; Host Management; Config page and host export |
| `src/tests.rs` | Live tests with `Rig` (`TELEPAD_TEST_SSH`, in CI's `files-live`), the vault test |

### telepad-gui

| Path | What it does |
|---|---|
| `src/main.rs` | Arguments (`--config`, `--db`, `--prefs`, `--history`, `--update-db`, `--open-ssh <alias>`), the X11 fallback, opens the window; no console window in Windows release builds |
| `src/core.rs` | `Core`: `State` + `Runtime`. `send(Msg)` is the only way into `update()`; it notifies the views. `GpuiWindow` is the `telepad_runtime::Window` (its calls come from any thread and go through a channel) |
| `src/shell.rs` | Top bar, sidebar, status bar, settings menu, what a page shows (`content`); asks before closing |
| `src/desk.rs` | `Desk`, the workspace: inner windows with tabs, move / resize (`Drag`), snap layouts, the strip of minimized windows; geometry is in pure functions with tests. `PageView` (#296): each window's page as a cached view, built again on a model change (focused window at once, the others after a pause), its own notify, or each second if it shows the time |
| `src/clock.rs`, `src/perf.rs` | #296: `clock::now` / `since` for time on screen (`Watch` marks the page); `TELEPAD_PERF=1` frame and page times on stderr |
| `src/picker.rs` | Searchable dropdowns: workspaces, open windows |
| `src/pages.rs` | Title, icon, closing message and first size of every page |
| `src/dialogs.rs` | Dialogs drawn while the model asks for them |
| `src/ui.rs` | What pages build with: `P` (model, drafts, `send`, `edit`), `Field` (a text field bound to a draft), `Act` buttons by risk, `Dialog`, `tool`, `Part`, `Framed` (rounded border), `lines` (a long page as a virtual list) (#301) |
| `src/table.rs` | The table every page uses: `Table::new` (cells as text, state in `Drafts::tables`) and `Table::controlled`; filter row, value list, fitted widths, pager, row drag, exports |
| `src/turn.rs` | `Spinner` and `Fan`: svgs turned by the window in the painted scene (`with_timed_transformation`, #296), nothing built again; 8 steps a second where the processor draws |
| `src/menu.rs` | Right-click menus as a list of `Item`s with submenus; the window shows one (`Core::menu`) |
| `src/hosts.rs` | Hosts page: table and cards (`Cards`: a `list` of card lines, only those on screen built, #296), cells, a host's right-click menu |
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
| `src/formula.rs` | Pictures of formulas (#328), drawn on background threads, kept by text, colour and size |
| `src/files_panel.rs`, `src/files_dialogs.rs`, `src/preview.rs` | The panel below (transfers, history, shelf, search, disk use), every dialog of a file window, previews and Quick Look (Markdown as text, nothing loaded from outside) |
| `src/database.rs` | Database windows: login, tree, the five tabs, data grid with editing, queries (in the text editor, `Kind::Query`), SQL log |
| `src/database_structure.rs`, `src/database_dialogs.rs` | The structure editor; every dialog (exact SQL before anything runs, export, import, dumps, SQL files) |
| `src/portainer.rs` | Portainers, Portainer - [name], Stack page (containers, compose file, review), Variables, and their dialogs |
| `src/docker.rs`, `src/cluster.rs` | Docker / Podman, Kubernetes and Docker Swarm pages, and their sections of a host page |
| `src/theme.rs` | Telepad's light and dark colours as gpui-kit's theme; `Palette` by role, its `Ink`s made only here (#301), `brand` logo colours |
| `src/icons.rs`, `src/assets.rs` | Phosphor glyphs (also as SVG for menus), system logos |
| `src/tests.rs` | Headless window tests (`#[gpui_kit::test]`): the real pages clicked, typed into and dragged |
| `src/tests_perf.rs` | #296: which pages a change builds; ignored timing tests (`--release --ignored`) |
| `assets/` | Fonts (Phosphor icons, Hack, Ubuntu for PDF exports), system logos, app icon (`.png`, `.ico`, `.icns`) |
| `build.rs` | Windows only: embeds `telepad.ico` and version info into `telepad.exe` with `winresource` |

### Data flow

```
          ┌──────── Msg (click, typing done, Tick) ────────┐
          │                                                ▼
   pages: fn(&P) → element                 update(&mut State, Msg, now)
          ▲                                                │ Vec<Effect>
          │                                                ▼
        State ◄──── Msg (HostsLoaded, Collected, …) ─── Runtime
                                                   (db, ssh, collector, http, OS)
```

- **My Computer** (#129): `Win::MyComputer` (layout key `local`) shows `Model::local` (a `HostState` with
  `HostEntry::local()`, alias `config::LOCAL_ALIAS` = "This computer", which no inventory alias can be);
  read by `Effect::CollectLocal` while the page is open (`update.rs` `local_due`). File and database
  windows find it through `update.rs` `host_of`; its file window is `files::Mode::Local` (both panes
  this computer, `FileSession::local_side`, transfers through `transfer::Remote` = `ThisComputer`).
- **Tables** (#153): build every new table with `crate::table` (`Table::new` for rows in memory,
  `Table::controlled` when the view keeps its own sort / filter state). Sort, filter boxes and page
  live in `Drafts::tables` (key per table); exports go through
  `Msg::Table` → `Effect::ExportTable` / `Effect::CopyText`.
- **Views** (`fn page(&P)`) read `p.m` (model) and `p.d` (drafts); their handlers answer with
  `p.send(Msg)` or `p.edit(…)` (form text, search filter, toggles — never I/O). They never call core I/O, `platform`, `rfd` or threads.
- **`update()`** is the only code that changes the `Model`. It does no I/O, takes the time
  as a parameter, and returns `Effect`s. Every behaviour change gets a test in `tests.rs`.
- **The runtime** (`telepad-runtime`) is the only app code that touches the database, ssh, network, files,
  clipboard or OS. Quick effects run inline and return a `Msg` immediately; slow ones
  (collection, update check/download) run on threads and report through channels that
  `Runtime::frame` drains. The UI thread never waits on ssh, the network or the OS password store
  (#299: every password-store call goes through `telepad-runtime/src/vault.rs` on a worker thread).

New feature checklist: add the `Msg` (and `Effect` if it needs the outside world) → handle it
in `update()` with a test → run the effect in `telepad-runtime` → draw/emit it in a view.

## Conventions

- **Where code goes** (#302): a value, a rule or a parser in `telepad-domain`; what touches a file, a host, a
  database or JSON text in `telepad-core`; behaviour in `telepad-app`. Text from outside becomes a checked
  value where it comes in (`Alias`), forms keep plain text until they are saved (`HostText`).
- **Long `update` functions are split** (#317): `update.rs`, `files.rs`, `db.rs`, `db_dump.rs`, `editor.rs`, `portainer.rs`, `security.rs`
  and `hostsync.rs` of `telepad-app`, and `run*` of `telepad-runtime`, only list groups of messages; the arms are in
  `<module>/<group>.rs` (map: `docs/crates/telepad-app.md`, `telepad-runtime.md`). No function there longer than
  about 300 lines.
- **`telepad-check --json`** prints its own types (`crates/telepad-check/src/json.rs`); a changed field of the
  model does not change the output unnoticed (`tests/fixtures/report.json`).
- Rust edition 2024; `cargo fmt --all`; `cargo clippy --workspace --all-targets -- -D warnings` clean;
  `cargo test --workspace` green.
- No `unwrap()`/`expect()` on anything that depends on a host, the config or the network.
- An error the code branches on is a typed variant (`thiserror`), never matched by its text (#300):
  `files::error::FileError` (`Cancelled`, `NeedPassword`, `WrongPassword`, `Other`; "cancelled" is
  decided by the cancel flag, `FileError::after`), `db::JobError` (`NoFile`, `Cancelled`, `Other`),
  `db::compress::OpenError` (`Choose`, `NoMatch`, `TooBig`, `ZipBomb`, `Other`),
  `files::sftp::SftpError` (`NoServer` → the `scp` fallback, `NotFound`, `Other`; a broken session is told by
  `Sftp::alive`, not by its message), `collector::ReadError` (`kind`: what the Hosts table says of a
  down host, #303), `files::text::DecodeError`, `model::BmcError` (#317). Messages shown to the user stay their `Display`.
- **Read-only**: nothing the app runs may change a remote host. `sudo` only as `sudo -n`.
  Two exceptions, both only in an interactive terminal the user opened, never in the background:
  `telepad-core/src/bmc_setup.sh` ("Set up BMC access…") prints the exact sudo commands, waits for
  Enter and lets sudo ask for the password (installs ipmitool and a read-only sudoers rule, nothing
  else); and Docker / compose / Swarm / Kubernetes actions (`docker_actions.rs`, owner decision on #26): the terminal
  prints the exact command and runs it only after Enter (`yes` for kill / remove / compose down).
  Container IDs, project names and paths from labels are validated and single-quoted.
  Portainer-managed stacks are never changed from Telepad (Open in Portainer only).
  The **Portainers** pages (#171, owner decisions on #171) reach a Portainer only through
  `ssh -N -L` to the host it runs on (never a direct network call), with an API access token
  from the OS password store; its certificate is pinned on first use. Reads are `GET` only.
  Exception (owner decision on #173): stacks and their containers are changed **only through
  the Portainer API** with the user's token, from a button the user clicked — stack start /
  stop / delete (confirmed, delete needs the name typed), the stack editor's Update (review
  first, UpdateDate check unless Overwrite), container start / stop / kill / restart / pause /
  resume / remove (kill / remove confirmed); never from a refresh or in the background; each
  change logged in `history.db` (kind `portainer`, never variable values). Git, Kubernetes and
  Edge stacks are changed in Portainer. The Docker / compose terminal actions of #26 still
  refuse Portainer stacks (they would bypass Portainer).
  Also in a user-opened terminal (owner decision on #126): **Log info**'s Register / Unregister
  Systemd Journal (`login_log.rs`) prints `sudo usermod -aG systemd-journal "$U"` /
  `sudo gpasswd -d "$U" systemd-journal` (`U=$(id -un)`), runs it after Enter and lets sudo ask
  for the password. Reading the logins is plain `journalctl` without sudo, only on open / Refresh.
  Third exception, in-app (owner decision on #49): **Authorized keys** (`authorized_keys.rs`; #78
  lists each host's `~/.ssh/authorized_keys` read-only, `cat` only) adds or
  removes one validated public key in the login user's `~/.ssh/authorized_keys` on the chosen
  hosts, only after the user typed `add` / `revoke`; never from a refresh. It refuses to revoke
  the key Telepad logs in with, touches no other line, and rewrites the file via a temp copy.
  Fourth exception, in-app (owner decision on #52–#54): the **database browser** (`db/`) changes
  database rows and structure only after the user saw the exact SQL and clicked Run (DROP /
  TRUNCATE: table name typed); grid edits post in one transaction, one row per statement. It
  reaches databases only through `ssh -N -L` (never a direct database port; owner decision on #129:
  the databases of **My Computer** connect straight to `127.0.0.1:<port>`, no SSH, no other address,
  `db::client::Session::connect_local`), changes nothing on the host, and stores passwords only in the OS password store (`keyring`), never in `telepad.db`.
  New connections are editable; Read-only is a per-connection switch. Import (#139) adds rows only
  after the mapping / row / SQL preview and Import, in one transaction, never on Read-only.
  **Run SQL file** (owner decision on #244) may run any statement of a `.sql` / `.sql.gz` /
  `.sql.zip` file, only after the preview (statement kinds, every dangerous statement and every
  database switch by line, client commands that are never sent) and the target database name
  typed, never on Read-only, never from a refresh or in the background; each run logged in
  `history.db`. **Export database** only reads (works on Read-only).
  Fifth exception, in-app (owner decision on #62): the **file window** (`files/`) copies files
  to or from the host only on a user action (Upload / Download, F5, drag and drop), over the
  login's SFTP subsystem (fallback `scp -O`; rsync with a dry run first, no `--delete`); never
  `sudo`. Existing files are replaced only after Overwrite / Newer only (Skip until chosen); writes go to
  `<name>.telepad-part` and are renamed when complete; uploads never send Windows modes
  (`scp` without `-p`). File operations (#63, `files/ops.rs`): new folder / file, rename,
  delete, permissions only from the window's dialogs (delete confirmed with the item list);
  names checked as one path element, renames never replace, links never followed.
  Move, paste and duplicate (owner decision on #254, `files/between.rs`): on a user action only;
  this computer directly, a host **only over SFTP** (rename; a copy is read and written through
  this computer), never a `cp` / `mv` command there; folders moved to / from / on a host are
  confirmed first; an original is deleted only after its copy is complete and its size checked.
  Editor (#64, `files/edit.rs`): writes only on Save, via `<name>.telepad-part` + rename with
  the file's mode (owner when allowed), and only if size / mtime still match what was loaded
  (else Overwrite / Reload / Show diff).
  Synchronize (#131, `files/compare.rs`) changes files only after the user saw the preview of every
  copy and delete and clicked Synchronize; deletes only with "Delete files the source does not
  have" (off by default, never both ways); links never followed.
  Also in a user-opened terminal (owner decision on #236): **Set up / Remove security read
  access…** installs / removes `/usr/local/libexec/telepad-secread` (root:root 0755, = `secread.sh`)
  and `/etc/sudoers.d/telepad-secread` (0440, `visudo -cf` first) with exactly
  `Defaults!<helper> !syslog, !pam_session` and `<user> ALL=(root) NOPASSWD: <helper> ""`
  (no arguments); it shows the helper's SHA-256 and the commands, runs them after Enter, sudo asks
  for the password. Never ask for broader sudo rules. The security read (#235-#240) itself is
  read-only: data lines (rules, IOCs, days) are compared, never run; no `/etc/shadow`, private keys
  or process environments; secrets masked (`security::mask`). Accept marks, approvals and Hunts are
  logged in `history.db` (kind `security`).
  **This computer** (owner request, #332): **Uninstall…** on My Computer starts a program's own uninstaller,
  only after the user saw the exact command and clicked; the command is read from the registry at the click
  and made only by `programs::uninstall_command`; started by `platform::run_shown` (Windows shell, UAC may
  ask), never silent, never `cmd /c`, Telepad never elevated; logged in `history.db` (kind `computer`).
  **Windows features** (owner request, #333): a box turns one feature on or off after the same kind of question;
  only `features::FeatureChange` (`dism` with `/NoRestart`, never `/Remove`) runs as administrator; read again
  afterwards; Telepad never restarts Windows.
- Remote script: POSIX `sh`, BusyBox-safe, every command guarded, `LC_ALL=C`.
- New metric = new section in `script.sh` + parser + fixture test (core) + view.
- OS-specific code only in `telepad-core/src/platform.rs` behind `#[cfg(target_os = ...)]`.
- Host fields are validated (`HostEntry::validate`) before saving or importing: single-line values,
  safe alias, no `Host`/`Match`/`Include` as per-host options — the DB is rendered into an ssh config.
- Schema changes: bump `SCHEMA_VERSION` in `store.rs` and migrate from the old `user_version`.
- Native file dialogs (`rfd`) only through `Runtime::pick` (#337), one at a time, never the blocking `rfd::FileDialog`
  (`clippy.toml` refuses it): a dialog runs its own message loop, so opened inside `dispatch`, while GPUI's app is
  borrowed, it ends Telepad. The window opens it when nothing is borrowed; what follows the choice runs on a thread;
  they are opened by the runtime, never by a view.
- Host values are passed to processes as separate arguments, never through a shell string.
- SSH: `BatchMode=yes` (never prompts), `StrictHostKeyChecking=accept-new`
  (trust on first use; changed keys still rejected).
- Self-update downloads only from `https://github.com/<repo>/releases/download/`, verifies the signature
  of `SHA256SUMS` (#316, `telepad-domain/src/release_sign.rs`; public keys in `src/keys/`) and the SHA-256 before anything is replaced, and never touches `telepad.db`, `preference.db`, `history.db`, `update.db`, `security_rules.toml`, `config` or `.env`.
- UI text may use any character (the system's fonts fill in); icons only from `icons.rs` (Phosphor).
- Test data uses documentation addresses (`192.0.2.0/24`, `198.51.100.0/24`) and made-up
  host names — never real inventory.
- **Colours** (#301): a view names a role (`pal(cx).danger`, `cx.theme().border`), never a hue or a hex value;
  hex only in `theme.rs` and `schemes.rs`.
- **GPUI** (#273): the window is GPUI since 0.11.0 (it was egui). Linux without a graphics driver
  (virtual machines) must work: X11 / XWayland with software OpenGL, checked in CI. Pages are cached
  views (#296): time on screen via `clock::now()`, nothing that turns by notifying on a timer, long
  pages as `list` / `uniform_list`.
- Conventional commits: `feat(collector): ...`, `fix(ui): ...`, referencing the issue (`#12`).
- Docs live in `README.md` (overview, install, quick start), `docs/USER_MANUAL.md` (every screen,
  button and message), `docs/DEVELOPER_GUIDE.md` (how the code works: MVU, inner windows, the table
  component, the editor, authorization and the Portainer API), `docs/crates/<crate>.md` (one page per
  workspace crate: modules, rules, how to extend it), `docs/DEPENDENCIES.md` (every outside library:
  what, who, where, when, why, how), `CONTRIBUTING.md` (build, workflow, releasing) and `SECURITY.md`.
  A change to the UI or behaviour updates the manual in the same PR; a change to a component the
  guide explains updates the guide; a new module updates its crate page; a new or removed library
  updates `docs/DEPENDENCIES.md`. Manual screenshots come from a demo
  lab (made-up hosts, keys and stacks), never the real inventory; no version-labelled sections.

## Configuration

| Item | Where |
|---|---|
| Host inventory | `--db <path>` / `TELEPAD_DB`, else `telepad.db` next to `config`, else next to the exe when it is portable (`portable` marker or existing db), else `platform::user_data_dir()` (`lib.rs: data_dir`) |
| First-run import source | `./config` (OpenSSH format) — or `--config <path>` / `TELEPAD_CONFIG`; only read while the DB is empty |
| Generated ssh config | `telepad.ssh_config` next to the DB (do not edit; regenerated on every change) |
| Fallback key for hosts without IdentityFile | `SSH_IDENTITY_FILE` in `.env` next to `config` |
| ssh binary override | `TELEPAD_SSH` env var (default: Windows `System32\OpenSSH\ssh.exe`, else `ssh`) |
| View settings | `settings` table `ui_overview_cards`, `ui_theme`, `ui_sidebar_collapsed`, `ui_editor_scheme` (#183, empty = follow the app theme), `ui_editor_keymap` (#205, empty = VS Code); `ui_workspace` is only read once (imported into `preference.db` as `<own>`, #94); `ui_compact_host_list` / `ui_group_by_status` are kept but unused since the host list went (#77) |
| History (#100) | `history.db` next to `telepad.db` (`--history <path>` / `TELEPAD_HISTORY`): `entries` table, one writer / reader thread in the runtime, flushed on exit; file windows (History tab) and database windows (SQL log) load their scope on open |
| Update Strategy (#122) | `update.db` next to `telepad.db` (`--update-db <path>` / `TELEPAD_UPDATE_DB`): `strategy` table (key → value: `paused`, `ping_on` / `ping_secs`, `live_*`, `slow_*`, `static_*`, `ssh_retry_secs`; out-of-range values read as defaults) + `last_facts` (alias, tier `static` / `slow`, JSON, `collected_at` Unix seconds) + `paused_hosts` (alias; follows a rename) — both pruned to the loaded aliases; one writer thread in the runtime, flushed on exit. ☰ ▸ Update Strategy… (`Win::Strategy`: Pause all, intervals, host list with per-host Pause / Refresh; also host page and right-click menu); ping rounds via `Effect::Ping` (no SSH) |
| Workspaces (#94) | `preference.db` next to `telepad.db` (`--prefs <path>` / `TELEPAD_PREFS`): `workspaces` table (label, kind `own` / `custom`, layout `x,y,w,h|minimized|maximized|active|tab;tab` per window, position, updated) + `prefs` (`current`, `legacy_imported`); written by a writer thread, autosave ≤ 1 / s, flushed on exit |
| File window folders | `settings` table `files_paths:<alias>` (`local
remote`, last folders per host) |
| File window favorites and visited folders (#249) | `settings` table `files_places:<alias>` (JSON `files::places::Places`, with the folder views and the thumbnail switch of #260; this computer under `This computer`); follow a rename of the host, go with a delete |
| Transfer settings (#131) | `settings` table `files_opts:<alias>` (`mode|newer|exclude;exclude|parallel|verify`, `Options::to_setting`) |
| Host Management file | `settings` table `hostsync_config_path` (default `~/.ssh/config`); writes keep a `config.telepad-*.bak` next to it |
| Remote Desktop settings (#102) | `rdp_settings` table (alias → JSON, `ON UPDATE / DELETE CASCADE` with `hosts`), schema 4; in JSON export / import as `rdp`; Open RDP: `platform::open_rdp_with` (temporary owner-only `.rdp` → mstsc / `open`; Linux `xfreerdp` args); never a password |
| Data grid hidden columns (#138) | `settings` table `db_hidden:<DbTarget::key>:<db>.<schema>.<table>` (one column name per line) |
| Security page (#235-#240) | `telepad.db` (schema 7): `sec_accepts` (alias → hosts ON UPDATE / DELETE CASCADE, check, key, note, who, at), `iocs` (kind, value unique; in the Config export), `sec_hosts` (mail sender, profiles off), `settings` key `security_settings` (JSON); `update.db` (version 2): `sec_baseline` (approved items), `sec_jobs` (last integrity / appscan JSON), `last_facts` slow JSON includes the security facts; `security_rules.toml` next to `telepad.db` (local application rules); host side: `/var/lib/telepad/audit/*.result`, the optional helper `/usr/local/libexec/telepad-secread` |
| Certificates (#233, #234) | `telepad.db` schema 8: `cert_hosts` (alias → hosts ON UPDATE / DELETE CASCADE; extra ports, SNI names, certificate paths), `settings` `cert_settings` (JSON thresholds); marks as `sec_accepts` (`cert_expected` / `cert_watch`, key = port\|sni\|sha or path\|sha); last read in `update.db` `sec_jobs` (kind `certs`); read by `secread.sh certs` (`telepad-check --certs`) |
| Config page (#226) | Sidebar → **Config**: lists every file above; Settings form / JSON document, both previewed and applied with a backup (`<file>.telepad-<stamp>.bak`); **Export all…** / **Import…** `telepad-config-<date>.zip`; `telepad-check --export-config <zip> [--with-history]`. JSON, not TOML; storage stays SQLite |
| Portainers (#171) | `portainers` table in `telepad.db` (no token); tokens in the OS password store (service "Telepad Portainer", key `portainer:<name lowercased>`); `telepad-check --portainer <name> [--json]` reads one headless |
| Database connections | `db_connections` table (user, database, save-password and read-only flags per `DbTarget::key`); passwords in the OS password store (service "Telepad database") |
| Update source | `settings` table `update_enabled` / `update_repo` / `update_auto_install` (☰ ▸ Software update…); check via the github.com `releases/latest` redirect (API only as fallback: 60 req/h per IP); default `yohannaftali/telepad` |

`.env`, `config`, `telepad.db`, `preference.db`, `history.db`, `update.db` and `telepad.ssh_config` are git-ignored: never commit an inventory.

## Validate

```
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release
cargo run --release --bin telepad-check -- <alias> [--json]
cargo run --release --bin telepad-check -- --check-update
cargo run --release --bin telepad-check -- --logins <alias>   # Log info read (#126)
cargo run --release --bin telepad-check -- --local [--json]   # My Computer read (#129)
cargo run --release --bin telepad-check -- --portainer <name> [--json]   # Portainer read (#171)
cargo run --release --bin telepad-check -- --portainer <name> --stack <stack>   # one stack: variable names, file size, containers (#173, read-only)
cargo run --release --bin telepad-check -- --export-config <file.zip> [--with-history]   # all settings as a zip (#226)
cargo run --release --bin telepad-check -- --security [--json] [alias ...]   # security findings (#235-#240)
cargo run --release --bin telepad-check -- --hunt [--json] all|<alias> ...   # IOC hunt (#238)
cargo run --release --bin telepad-check -- --certs [--json] [alias ...]   # TLS certificates (#233, #234)
cargo run --release --bin telepad   # GUI
```

## Release

Bump `version` in `Cargo.toml`, add a `CHANGE_HISTORY.md` entry, commit, push, then
push tag `v<version>`. `.github/workflows/release.yml` builds `telepad-<version>-<os>-<arch>.zip`
for windows-x86_64, linux-x86_64, linux-aarch64, macos-aarch64 and macos-x86_64
(`scripts/package-windows.ps1`, `scripts/package-unix.sh`), checks each, and publishes them
all with `.sha256` files and `SHA256SUMS` in one **draft** release, which the owner signs and publishes with
`pwsh scripts/sign-release.ps1 <version>` (#316; never a key or passphrase in the repo or GitHub). A release the owner asked for
is signed and published by the agent with the `signer` skill (settings: `.claude/signer.json`) if this computer has the key;
the agent never sees the passphrase. Zip names must match `update::asset_name`; on Unix
the updater sets the execute bit on `telepad-check` (`platform::make_executable`).

## Tracked Issues
| ID | Title | Status | Last Checked |
|----|-------|--------|--------------|
| #4 | feat(ui): overview table — sortable, resizable columns | closed | 2026-11-17 |
| #5 | fix(ui): host detail header buttons cut off on narrow windows | closed | 2026-11-17 |
| #6 | fix(ui): "→" renders as a box in table headers | closed | 2026-11-17 |
| #7 | fix(release): Windows .sha256 has CRLF | closed | 2026-11-17 |
| #8 | feat(ui): compact host list for large inventories | closed | 2026-11-17 |
| #16 | feat(ui): overview cards, bigger Overview button, Add host in menu | closed | 2026-11-17 |
| #10 | feat(release): Windows installer alongside the portable zip | closed | 2026-11-17 |
| #21 | feat(ui): Telepad app icon | closed | 2026-11-17 |
| #23 | fix(ui): IdentityFile Browse cannot reach ~/.ssh on macOS | closed | 2026-11-17 |
| #9 | feat(release): macOS Telepad.app in a .dmg (unsigned) | closed | 2026-11-17 |
| #25 | feat(collector): overview flags for reboot needed, pending updates and end-of-life OS | closed | 2026-11-17 |
| #26 | feat(docker): container shell, actions and compose/run command view | closed | 2026-11-17 |
| #27 | feat(ui): light / dark / system theme switch | closed | 2026-11-17 |
| #28 | feat(cluster): Docker Swarm and Kubernetes panel | closed | 2026-11-17 |
| #34 | fix(update): update check fails behind a shared IP (GitHub API rate limit) | closed | 2026-11-18 |
| #36 | perf(collector): tiered collection — live, 6-hourly, daily and ping-only checks | closed | 2026-11-18 |
| #37 | feat(ui): Overview — Docker page grouping containers of all hosts by stack | closed | 2026-11-18 |
| #38 | fix(ui): overview buttons look flat in light and dark themes | closed | 2026-11-18 |
| #41 | fix(ui): Hosts menu as icon-only hamburger at the top right | closed | 2026-11-18 |
| #42 | feat(import): import hosts from pasted plain text | closed | 2026-11-18 |
| #43 | feat(ui): reorder hosts by drag and drop in host list and overview table | closed | 2026-11-18 |
| #45 | fix(store): Merge import puts new hosts between existing ones | closed | 2026-11-18 |
| #49 | feat(keys): add or revoke an SSH public key on selected servers | closed | 2026-11-18 |
| #52 | feat(db): HeidiSQL-style database browser — connect, browse tables and run queries | closed | 2026-11-19 |
| #53 | feat(db): edit, insert and delete rows in the database Data grid | closed | 2026-11-19 |
| #54 | feat(db): edit table structure — columns, indexes, foreign keys | closed | 2026-11-19 |
| #58 | feat(hosts): Host Management window — compare and sync Telepad hosts with an OpenSSH config | closed | 2026-11-19 |
| #62 | feat(files): WinSCP-style file window — local and remote panes with transfers | closed | 2026-11-19 |
| #63 | feat(files): file operations — new, rename, delete, permissions | closed | 2026-11-20 |
| #64 | feat(files): built-in VS Code-like editor for local and remote files | closed | 2026-11-20 |
| #71 | fix(ui): copy and paste do not reach the system clipboard in text fields | closed | 2026-11-20 |
| #76 | feat(ui): colour action buttons by risk — red delete / revoke, yellow edit, green add | closed | 2026-11-20 |
| #77 | feat(ui): WinBox-style single window — page sidebar, inner windows (move, resize, minimize, maximize, tabs), in-window dialogs | closed | 2026-11-20 |
| #78 | feat(keys): Authorized keys page — list keys by server and by public key, add / revoke | closed | 2026-11-20 |
| #83 | feat(ui): Hosts page polish — full-width table, auto-fit columns, search in page, hover, SSH / Files buttons, sidebar cleanup | closed | 2026-11-20 |
| #84 | feat(docker): Docker / Podman page name and Kubernetes / Docker Swarm pages | closed | 2026-11-20 |
| #85 | feat(keys): key groups from authorized_keys comments, add into a group, edit the file in the editor | closed | 2026-11-20 |
| #86 | fix(ui): light theme too light — clearer backgrounds, window borders and buttons | closed | 2026-11-20 |
| #92 | feat(ui): searchable open-windows picker in the top bar, Theme moves to ☰ Settings | closed | 2026-11-21 |
| #93 | feat(ui): add / import / export hosts on the Host Management page, slimmer ☰ menu | closed | 2026-11-21 |
| #94 | feat(ui): named workspaces (WinBox style) saved in preference.db, window arrange (tile, stack, minimize all) | closed | 2026-11-21 |
| #99 | feat(ui): workspaces reopen file, database and editor windows; reset unsaved settings on leave, transfers keep running | closed | 2026-11-22 |
| #100 | feat(history): log file transfers and database commits (HeidiSQL-style SQL log) | closed | 2026-11-22 |
| #101 | feat(keys): My keys tab — list local keys, generate key pairs, convert between OpenSSH, PuTTY and other formats | closed | 2026-11-22 |
| #102 | feat(rdp): saved Remote Desktop settings per host, open with a generated .rdp, import / export .rdp | closed | 2026-11-22 |
| #107 | feat(keys): OpenPGP export and import in My keys | closed | 2026-11-22 |
| #108 | feat(rdp): save the Remote Desktop password in Windows Credential Manager (optional) | closed | 2026-11-22 |
| #110 | fix(store): create history.db, preference.db and telepad.db readable by the owner only (macOS / Linux) | closed | 2026-11-22 |
| #111 | fix(history): neutralise formula cells in the CSV export | closed | 2026-11-22 |
| #112 | fix(keys): restrict the generated key before moving it; ACL by SID, permission failure as a warning | closed | 2026-11-22 |
| #122 | feat(collector): Update Strategy page — pause, per-tier intervals, ping check, last facts kept in update.db | closed | 2026-11-23 |
| #125 | fix(collector): hosts that drop ICMP ping stay down until the SSH retry after one failed SSH attempt | closed | 2026-11-24 |
| #126 | feat(keys): Log info page — SSH logins from the systemd journal per host, Register / Unregister journal access | closed | 2026-11-24 |
| #129 | feat(local): My Computer page — monitor this PC like a host, terminal, files and local databases | closed | 2026-11-24 |
| #130 | fix(files): whole file row (.. row, icon, Modified, Size cells) selects on click; centre text vertically | closed | 2026-11-24 |
| #131 | feat(files): compare directories, synchronize, diff between panes and transfer settings | closed | 2026-11-24 |
| #134 | fix(files): Windows legacy junctions (My Documents) — hide system folders, open the link target instead of Access denied | closed | 2026-11-24 |
| #135 | feat(editor): git-style Diff colours (+ green added, - red deleted) and synchronized scrolling | closed | 2026-11-24 |
| #136 | fix(ui): opening an already open page restores and raises its window (minimized or behind) | closed | 2026-11-24 |
| #137 | fix(ui): table cells and headers react to clicks anywhere in the cell — database grid select / centring, sort on header click | closed | 2026-11-24 |
| #138 | feat(db): data grid filter row, column chooser and pager footer (Senar / wtbapp style, 100 rows default) | closed | 2026-11-24 |
| #139 | feat(db): export and import table data (SQL, CSV, Excel) | closed | 2026-11-24 |
| #140 | feat(keys): Log info pager as a sticky footer with record info and first / previous / next / last | closed | 2026-11-24 |
| #143 | fix(ui): Hosts table fills the page width, auto-resizes columns, Flags not clipped and readable | closed | 2026-11-24 |
| #144 | feat(hosts): optional host groups — Groups page, Ungrouped, Hosts - [Group] page, group on cards | closed | 2026-11-24 |
| #145 | feat(hosts): user-defined clusters separate from groups — Clusters page, Hosts - [Cluster] page, cluster on cards | closed | 2026-11-24 |
| #151 | feat(ui): shared table header component — header background, hover highlight, right-aligned sort icon | closed | 2026-11-25 |
| #152 | feat(ui): pager footer — record info left, controls right, continuous mode toggle (wtbapp / Senar style) | closed | 2026-11-25 |
| #153 | feat(ui): table framework — simple and paged tables, sort and filter row everywhere, right-click menu with Filter by, Clear All Filters, export CSV / Excel / PDF, Copy as JSON | closed | 2026-11-25 |
| #156 | fix(ui): simple tables do not fill the page like Hosts, and header title / filter heights are unbalanced | closed | 2026-11-25 |
| #157 | feat(ui): Hosts cards with equal height and whole-card click, sortable Group / Cluster columns instead of By group, shown by default | closed | 2026-11-25 |
| #160 | feat(hosts): reorder groups and clusters by drag and drop, like the Hosts page | closed | 2026-11-25 |
| #163 | feat(hosts): click a host's group or cluster on the Hosts page to open its hosts page | closed | 2026-11-26 |
| #164 | fix(ui): table filter box is shorter than the title and data rows; make them the same height | closed | 2026-11-25 |
| #167 | fix(ui): light theme blue-grey palette for sidebar, buttons, headers and title bars; dark blue title and table header in dark theme | closed | 2026-11-26 |
| #168 | feat(ui): Windows 11-style snap layouts when dragging inner windows | closed | 2026-11-26 |
| #169 | feat(hosts): click the Hosts - [group / cluster] title to go back to its parent page | closed | 2026-11-26 |
| #170 | feat(ui): filter box trailing funnel icon opens a searchable value dropdown (select2 style) | closed | 2026-11-26 |
| #171 | feat(portainer): Portainers page — register Portainer servers with an API token, per-Portainer page with environments and stacks (read-only, SSH tunnel) | closed | 2026-11-26 |
| #173 | feat(portainer): manage stacks and their containers through the Portainer API — start / stop / delete, stack editor with env variables and update, container actions | closed | 2026-11-26 |
| #176 | feat(portainer): Stack page with Containers and Editor tabs, opened by double-click on a stack or Open stack on the host page | closed | 2026-11-26 |
| #180 | fix(store): Update Telepad on a database from a newer Telepad, and open newer but compatible schemas | closed | 2026-11-26 |
| #181 | fix(ui): grey secondary text too faint — lighter in the dark theme, darker in the light theme | closed | 2026-11-26 |
| #182 | feat(editor): change indentation — tabs / spaces, size 2 / 4 / 8, convert and re-indent | closed | 2026-11-26 |
| #183 | feat(editor): colour schemes (Dark Modern, Light Modern, Monokai, Solarized, Red, …) and a language picker for syntax highlighting | closed | 2026-11-26 |
| #187 | docs: refresh README and user manual — no version tour, new screenshots, more detail on groups, clusters, Swarm, Kubernetes, Portainer, containers, keys, Host Management | closed | 2026-11-27 |
| #188 | docs: developer guide — how the egui UI is built (tables, searchable dropdown, pagination, editor) and how authorization and outside APIs work | closed | 2026-11-27 |
| #193 | feat(sensors): GPU and Windows sensors — nvidia-smi, LibreHardwareMonitor on Windows, and why Sensors is empty | closed | 2026-11-27 |
| #196 | feat(sensors): driver-free Windows sensors — AMD graphics via ADLX, NVMe drive temperature | closed | 2026-11-30 |
| #198 | fix(local): My Computer read takes ~19 s on Windows — docker inspect of every running container | closed | 2026-11-27 |
| #201 | feat(editor): indentation Size as an editable field with a 2 / 4 / 8 dropdown | closed | 2026-11-27 |
| #203 | feat(editor): clickable line ending and encoding in the status bar — LF / CRLF, Reopen / Save with Encoding | closed | 2026-11-27 |
| #204 | feat(editor): open another file from the editor on the same host or this computer | closed | 2026-11-27 |
| #205 | feat(editor): keyboard shortcut profiles — VS Code, Sublime, JetBrains, Notepad++, Emacs, nano — with go to line, matching bracket, copy all | closed | 2026-11-27 |
| #211 | feat(local): My Computer — Windows security and update status, installed applications | closed | 2026-11-27 |
| #216 | feat(sensors): Graphics section — VRAM size and use, GPU load, driver, every adapter | closed | 2026-11-30 |
| #218 | fix(ui): light theme table headers, title bars, sidebar page and pager buttons in the dark theme's navy | closed | 2026-11-30 |
| #223 | fix(ui): table filter box padded inside its row, same height as the Groups search box, own blue filter row; pointer cursor on links and buttons | closed | 2026-12-10 |
| #224 | feat(ui): sidebar shortcut to this computer files below Portainers; modern sidebar buttons and toggle | closed | 2026-11-30 |
| #225 | fix(ui): tab bars look like tabs - light / dark blue inactive tabs, shared tab widget (Authorized keys, database, Stack page) | closed | 2026-11-30 |
| #226 | feat(config): Config page - every config file and database, edit by form or JSON, export / import all settings as a zip | closed | 2026-11-30 |
| #233 | feat(certs): Certificates page — TLS certificates served by each host (ports, STARTTLS, containers, SNI), kind, expiry and overview flags | closed | 2026-12-14 |
| #234 | feat(certs): certificate files on disk (Zimbra, acme.sh, certbot, Nginx Proxy Manager) and a renewed-but-not-deployed flag | closed | 2026-12-14 |
| #235 | feat(security): Security page — exposed sensitive services, mail queue, host audit results and stale audits | closed | 2026-12-14 |
| #236 | feat(security): read-only security helper with one argument-less sudoers rule, installed from a user-opened terminal | closed | 2026-12-14 |
| #237 | feat(security): startup entries, all accounts' SSH keys, suspicious processes, outbound connections and hardening against an approved baseline | closed | 2026-12-14 |
| #238 | feat(security): central IOC list, continuous matching and a read-only Hunt across all hosts | closed | 2026-12-14 |
| #239 | feat(logs): security events — SSH / mail / web log rules for password spraying, success after failures, web shell requests and injection payloads | closed | 2026-12-14 |
| #240 | feat(security): application check profiles — web shells, secrets in public folders, advisory rules on file and running copy, app end of support | closed | 2026-12-14 |
| #243 | fix(db): Query tab fails on DELIMITER in MySQL / MariaDB routine dumps (ERROR 1064) | closed | 2026-12-18 |
| #244 | feat(db): SQL dumps as .sql / .sql.gz / .sql.zip — compressed table export / import, whole-database dump and Run SQL file restore | closed | 2026-12-18 |
| #246 | fix(ui): dialogs open off-centre — Software update, host editor, import, How it runs, cell value | closed | 2026-12-21 |
| #248 | feat(files): bring file explorer features inspired by Arke to the Files window (overview) | closed | 2026-12-21 |
| #249 | feat(files): navigation — back / forward, clickable path bar, recent folders and favorites | closed | 2026-12-21 |
| #250 | feat(files): keyboard control of the file panes and a status row | closed | 2026-12-21 |
| #251 | feat(files): tabs in each pane and a shelf to collect files from several folders | closed | 2026-12-21 |
| #252 | feat(files): preview pane and Quick Look for text, images, Markdown and archives | closed | 2026-12-21 |
| #253 | feat(files): search in subfolders by name, type, size, date and content | closed | 2026-12-21 |
| #254 | feat(files): cut, copy, paste, move and duplicate, and drop files from the file manager | closed | 2026-12-21 |
| #255 | feat(files): undo / redo, and the Recycle Bin for deletes on this computer | closed | 2026-12-21 |
| #256 | feat(files): transfer queue — pause, resume, retry, several files at once, verify, keep both | closed | 2026-12-21 |
| #257 | feat(files): batch rename with preview | closed | 2026-12-21 |
| #258 | feat(files): archives — look inside, extract and compress zip and tar.gz | closed | 2026-12-21 |
| #259 | feat(files): folder sizes, disk use by folder and checksums in Properties | closed | 2026-12-21 |
| #260 | feat(files): remember view per folder, grouping, and an icon view with thumbnails | closed | 2026-12-21 |
| #273 | feat(gui): Telepad window with GPUI instead of egui (overview) | closed | 2026-12-22 |
| #274 | refactor(runtime): move the runtime out of the egui crate into telepad-runtime | closed | 2026-12-21 |
| #275 | feat(gui): trial window with GPUI — shell and Hosts page on the real runtime, go / stop gate | closed | 2026-12-21 |
| #278 | feat(gui): GPUI inner windows, workspaces and pickers | closed | 2026-12-21 |
| #279 | feat(gui): GPUI table component with filters, value list, pager and exports | closed | 2026-12-21 |
| #280 | feat(gui): GPUI pages - Monitor (My Computer, host page, groups, clusters, security, certificates) | closed | 2026-12-22 |
| #281 | feat(gui): GPUI pages - Containers (Docker / Podman, Kubernetes, Docker Swarm, Portainers) | closed | 2026-12-22 |
| #282 | feat(gui): GPUI pages - Tools (keys, Host Management, Log info, Update Strategy, Config) | closed | 2026-12-22 |
| #283 | feat(gui): GPUI text editor | closed | 2026-12-22 |
| #284 | feat(gui): GPUI Files window | closed | 2026-12-22 |
| #285 | feat(gui): GPUI database windows | closed | 2026-12-22 |
| #286 | feat(gui): the GPUI window becomes telepad, egui goes, release 0.11.0 | closed | 2026-12-22 |
| #296 | fix(gui): window lags — every change and every spinner step redraws all open windows and rows | closed | 2026-12-22 |
| #297 | fix(files): in a small window the file lists get no height and the status row overlaps the panel tabs | closed | 2026-12-22 |
| #299 | fix(runtime): password-store calls off the UI thread | closed | 2026-12-22 |
| #300 | refactor(core): typed errors instead of matching error text | closed | 2026-12-22 |
| #301 | refactor(gui): split the runtime by area, one virtual-list helper, colours in the palette, Secret zeroized | closed | 2026-12-22 |
| #302 | chore(arch): telepad-domain crate, value types and DTOs for telepad-check --json | closed | 2026-12-22 |
| #303 | fix(ui): Hosts table cuts a down host's error to a few letters in a narrow window | closed | 2026-12-22 |
| #306 | fix(collector): macOS hosts show the processor as "?" — read Apple M-series / Intel CPU, cores, OS, uptime, load, memory | closed | 2026-12-22 |
| #312 | fix(security): update serde_json and calamine, run cargo audit in CI | closed | 2026-12-23 |
| #313 | fix(config): import settings and history off the UI thread, in one transaction | closed | 2026-12-23 |
| #314 | fix(files): Cancel stops a running rsync | closed | 2026-12-23 |
| #315 | fix(collector): limit host output, report crashed workers, safe number parsing | closed | 2026-12-23 |
| #316 | feat(update): signed releases | closed | 2026-12-23 |
| #317 | refactor(app): split the long update functions, typed errors for the rest | closed | 2026-12-23 |
| #318 | chore: #302 leftovers and outdated review notes | closed | 2026-12-23 |
| #326 | feat(ui): open a new page maximized instead of at a small fixed size | closed | 2026-12-23 |
| #327 | feat(editor): Markdown files with Code, Preview and Side by side views | closed | 2026-12-23 |
| #328 | feat(editor): LaTeX — colours for .tex files, formulas in the Markdown preview and a simplified preview | closed | 2026-12-23 |
| #331 | fix(ui): windows of this computer do not reopen when the inventory has no hosts | closed | 2026-12-23 |
| #332 | feat(local): uninstall a program from My Computer's Installed applications | closed | 2026-12-23 |
| #333 | feat(local): Windows features on My Computer — see them and turn them on or off | closed | 2026-12-23 |
| #337 | fix(runtime): Telepad closes by itself while a file dialog is open (Config, Export all…) | ready-for-review | 2026-12-24 |
