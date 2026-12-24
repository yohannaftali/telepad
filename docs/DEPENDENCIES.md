# Outside libraries

Every crate Telepad depends on directly, answered the same way (5W 1H):

- **What** — what the library is.
- **Who** — which Telepad crate depends on it.
- **Where** — the modules that use it.
- **When** — the situations where it is useful (what the user is doing when it runs).
- **Why** — why Telepad uses it rather than something else or its own code.
- **How** — how Telepad uses it: features turned on or off, the API we call, rules.

Versions are in the workspace [`Cargo.toml`](../Cargo.toml) (`[workspace.dependencies]`) and
in [`crates/telepad-core/Cargo.toml`](../crates/telepad-core/Cargo.toml). Crate docs:
[telepad-domain](crates/telepad-domain.md) · [telepad-core](crates/telepad-core.md) · [telepad-app](crates/telepad-app.md) ·
[telepad-runtime](crates/telepad-runtime.md) · [telepad-gui](crates/telepad-gui.md) ·
[telepad-check](crates/telepad-check.md) ·
[developer guide](DEVELOPER_GUIDE.md).

**Adding a library:** prefer the standard library or a few lines of our own code; when a
library is worth it, add it with only the features we need (`default-features = false` where
it helps), keep it in the crate that needs it (never a GUI library outside `telepad-gui`, no
library at all in `telepad-app`, only ones that compute in `telepad-domain`: its
`tests/boundary.rs` lists them), and add an entry here in the same PR.

**Known flaws:** CI runs `cargo audit` on every pull request and once a week and fails on a
published advisory, or on a library that is unmaintained or unsound. Update the library first
(`cargo update -p <crate>`); only when no fixed version can be used, add the advisory to
[`.cargo/audit.toml`](../.cargo/audit.toml) with the reason it does not matter here. Run it
yourself with `cargo audit --deny unmaintained --deny unsound`.

**Contents:** [Overview](#overview) · [GUI](#gui) · [Storage and data](#storage-and-data) ·
[Network, TLS and updates](#network-tls-and-updates) · [Databases](#databases) ·
[Files and exports](#files-and-exports) · [Keys and cryptography](#keys-and-cryptography) ·
[Platform](#platform) · [Build](#build)

## Overview

| Library | Crate | Used for |
|---|---|---|
| [gpui-kit](#gpui-kit) | gui | the window and every widget |
| [async-channel](#async-channel) | gui | results of threads to the window |
| [pulldown-cmark](#pulldown-cmark) | domain | Markdown in the file preview and the editor |
| [rfd](#rfd) | runtime | native open / save file dialogs |
| [raw-window-handle](#raw-window-handle) | runtime | the window a file dialog belongs to |
| [arboard](#arboard) | runtime | system clipboard |
| [rusqlite](#rusqlite) | core | `telepad.db`, `preference.db`, `history.db`, `update.db` |
| [serde / serde_json](#serde-and-serde_json) | core, check | JSON import / export, `--json`, Portainer API, saved facts |
| [image / resvg](#image-and-resvg) | core | pictures in the file preview |
| [latex-rust](#latex-rust) | core | formulas in the Markdown and LaTeX preview |
| [trash](#trash) | core | Recycle Bin / Trash of this computer |
| [toml](#toml) | core | application rules of the Security page (#240) |
| [thiserror](#thiserror) | domain, core | typed error enums |
| [regex](#regex) | domain, core | editor find / replace; security masking, STIX patterns, log lines |
| [encoding_rs](#encoding_rs) | domain | editor Reopen / Save with Encoding |
| [ureq](#ureq) | core | self-update HTTPS requests |
| [semver](#semver) | domain, core | version comparison (updates, Portainer minimum) |
| [self-replace](#self-replace) | core | replacing the running executable |
| [zip](#zip) | core | unpacking the release zip; Config page export / import (#226); `.sql.zip` / `.csv.zip` (#244); archives in the file window (#258) |
| [tar](#tar) | core | tar / tar.gz archives in the file window (#258) |
| [flate2](#flate2) | core | gzip of SQL / CSV exports and database dumps; reading `.gz` files (#244) |
| [sha2](#sha2) | domain, core | SHA-256 of downloads, key fingerprints, certificate pins, file checksums |
| [minisign-verify](#minisign-verify) | domain | the signature of a release before it is installed (#316) |
| [notify-rust](#notify-rust) | core | the notification at the end of a long copy (#256) |
| [md-5](#md-5) | core | MD5 of a file in the file window's Properties |
| [rustls](#rustls) | core | TLS to Portainer with a pinned certificate |
| [keyring](#keyring) | core | database passwords and Portainer tokens in the OS password store |
| [mysql](#mysql) / [postgres](#postgres) | core | database browser drivers |
| [csv](#csv) / [calamine](#calamine) / [rust_xlsxwriter](#rust_xlsxwriter) | core | table data export / import (CSV, Excel) |
| [pdf-writer / ttf-parser / miniz_oxide](#pdf-writer-ttf-parser-and-miniz_oxide) | core | PDF table export; gzip of the security helper's setup script |
| [ssh-key](#ssh-key) | core | OpenSSH keys in My keys |
| [RustCrypto key crates](#rustcrypto-key-and-cipher-crates) (rsa, ed25519-dalek, p256, p384, pkcs8, sec1, aes, cbc, argon2, hmac, sha1, base64, rand_core, zeroize) | core | reading and converting private key formats |
| [p12-keystore](#p12-keystore) | core | PKCS#12 (`.p12` / `.pfx`) keys |
| [pgp](#pgp) | core | OpenPGP key import / export |
| [sysinfo](#sysinfo) | core | Free space in the file windows; on Windows also the My Computer facts |
| [wmi](#wmi) | core (Windows) | thermal zone check and, if it runs, LibreHardwareMonitor's sensors on My Computer |
| [windows-sys](#windows-sys) | core (Windows) | Windows Credential Manager for RDP passwords, drive temperatures, starting uninstallers |
| [winresource](#winresource) | gui (build, Windows) | icon and version info in `telepad.exe` |

Not a library but just as important: Telepad uses the **system OpenSSH client** (`ssh`,
`scp`, `ssh-keygen`) as a process, never an SSH library, so the user's `config`, keys, agent
and `known_hosts` work exactly as in their terminal.

## GUI

### gpui-kit

- **What:** [gpui-kit](https://github.com/longbridge/gpui-kit) is [GPUI](https://gpui.rs/), the UI
  framework of the Zed editor, with Longbridge's components on top (buttons, fields, menus, a text
  editor, virtual lists). Apache-2.0.
- **Who:** `telepad-gui` only.
- **Where:** everywhere in it; `core.rs` and `ui.rs` keep most of its API away from the pages.
- **When:** all the time — every page, inner window, dialog, table and the editor.
- **Why:** drawn by the graphics card and only after a change, so an idle window costs almost
  nothing; text editor, menus and lists of 100 000 rows ready to use; the same code on Windows
  (Direct3D), macOS (Metal) and Linux (Vulkan or OpenGL, also in software). It replaced egui in
  0.11.0 (#273); measurements in the [study](studies/gpui.md).
- **How:** exact version `=1.1.0` (the API still moves between versions); feature `test-support` in
  tests only. One OS window; colours, fonts and buttons by risk are set in `theme.rs`. Its Markdown
  view is not used, as it would load pictures from the network. See the [developer guide](DEVELOPER_GUIDE.md#gpui-as-telepad-uses-it).

On Linux `main.rs` asks **wgpu** (Apache-2.0 / MIT), which GPUI draws with there, whether a real Vulkan
device exists; same version as GPUI's, so nothing is added to the build.

### async-channel

- **What:** a channel whose receiver can be awaited. Apache-2.0 / MIT.
- **Who:** `telepad-gui`.
- **Where:** `core.rs` (`GpuiWindow`).
- **When:** a background thread asks for a frame, a copy or the end.
- **Why:** the runtime calls the window from any thread; GPUI's state belongs to its own one.

### pulldown-cmark

- **What:** a CommonMark (Markdown) parser that gives a stream of events.
- **Who:** `telepad-domain`, without its HTML feature.
- **Where:** `files/markup.rs` (`markdown`).
- **When:** a `.md` file is previewed in a file window (#252) or in the editor (#327).
- **Why:** Telepad draws the text itself from the events, so a link is only shown with its
  address and a picture only by its text: nothing is opened or loaded.

### rfd

- **What:** "Rust File Dialog" — the operating system's native open / save / folder dialogs
  (Windows common dialogs, macOS `NSOpenPanel`, GTK / portal on Linux).
- **Who:** `telepad-runtime`.
- **Where:** `src/dialog.rs` (`Dialog`, `Runtime::pick`); each area builds its `rfd::AsyncFileDialog`.
- **When:** choosing an IdentityFile, importing / exporting hosts, `.rdp` files, keys,
  database import / export files, table exports, the Host Management config file.
- **Why:** users expect their own OS dialog (favourites, network drives, recent places);
  drawing our own would be worse and much more code.
- **How:** a view returns a `Msg`, `update()` returns an `Effect::Pick…`, and the runtime prepares
  the dialog with `Runtime::pick`. The window opens it when nothing of it is borrowed; the blocking
  `rfd::FileDialog` would end Telepad (#337) and is refused by `clippy.toml`. Views never call it.

### raw-window-handle

- **What:** the traits by which Rust windows give their native handle.
- **Who:** `telepad-runtime`.
- **Where:** `src/dialog.rs` (`Dialog::over`).
- **When:** a file dialog opens.
- **Why:** `rfd` takes the owner window by these traits; so the dialog stays in front of Telepad and
  the runtime still knows no GUI toolkit. `rfd` and GPUI bring the library anyway.
- **How:** the GPUI window passes itself: `dialog.over(window)`.

### arboard

- **What:** cross-platform access to the system clipboard (text and images).
- **Who:** `telepad-runtime`.
- **Where:** `src/lib.rs` (`arboard::Clipboard::new()`, `set_text`, `get_text`).
- **When:** copy buttons (Copy as JSON from a table, copy paths in the file window, copy a
  key in My keys) and "Paste from clipboard" buttons (pasted host import, #42).
- **Why:** Ctrl+C / Ctrl+V inside text fields go through GPUI; the runtime has buttons of its own
  that copy or paste and knows no window.
- **How:** `default-features = false` (text only, no image support). Called only from the
  runtime for `Effect::ReadClipboard` and the `CopyText` effects; a failure is shown as a
  message, never a panic.

## Storage and data

### rusqlite

- **What:** Rust bindings for SQLite, the embedded SQL database.
- **Who:** `telepad-core`.
- **Where:** `store.rs` (`telepad.db`), `prefs.rs` (`preference.db`), `history.rs`
  (`history.db`), `strategy.rs` (`update.db`).
- **When:** on start (load hosts, settings, workspaces, Update Strategy), whenever the user
  saves a host / group / connection / Portainer, on every logged transfer or SQL statement,
  and when facts are kept for the next start.
- **Why:** one file per store, transactions (an import either fully happens or not at all),
  schema migrations, no server to run, and the file is easy to back up or copy to another PC.
- **How:** feature `bundled` — SQLite is compiled in, so no system library is needed and every
  platform has the same version. Schema version in `PRAGMA user_version`, migrations step by
  step in `Store::open`; `check_newer_schema` opens read-only first (#180). Files are made
  owner-only (`platform::restrict_db_files`, #110). In the GUI each of `preference.db`,
  `history.db`, `update.db` has its own writer thread.

### serde and serde_json

- **What:** serde is Rust's standard serialization framework (`#[derive(Serialize,
  Deserialize)]`); serde_json reads and writes JSON with it.
- **Who:** `telepad-domain` (serde: the traits; serde_json in its tests only), `telepad-core` and
  `telepad-check` (both).
- **Where:** `telepad-check/src/json.rs` (reports for `--json`), `store.rs` (JSON host export / import, Remote
  Desktop settings column), `rdp.rs`, `strategy.rs` (saved facts), `portainer.rs` (API
  responses), `update.rs` (GitHub API fallback), `cluster.rs` / `docker_actions.rs` (Docker
  and Kubernetes JSON output), `table_export.rs` (Copy as JSON), `local_keys.rs` (JWK keys),
  `telepad-check/src/main.rs`.
- **When:** exporting / importing hosts as JSON, `telepad-check --json`, every Portainer read,
  saving last known facts, Copy as JSON, reading `docker inspect` output.
- **Why:** the de-facto standard; derive macros keep the types and their JSON in one place.
- **How:** feature `derive`. Remote JSON (Portainer, Docker) is read into small structs with
  only the fields we need, so unknown fields are ignored and secrets such as stack `Env`
  values are never even parsed.

### latex-rust

- **What:** reads a formula in LaTeX notation and lays it out as SVG, in pure Rust, with the font STIX Two Math built in
  (SIL Open Font License; its text is in `licenses/` of every package).
- **Who:** `telepad-core`.
- **Where:** `files/formula.rs` (`draw`), drawn to pixels by `resvg`.
- **When:** a formula of a `.md` or `.tex` preview is shown (#328); always on a background thread.
- **Why:** no LaTeX installation, browser or JavaScript. Compared with `ratex-svg` 0.1.16 (KaTeX fonts, knows
  `\newcommand`): the same formulas, speed and program size, but about 12 new crates instead of about 60. Both came
  through 1.4 million random inputs without a crash.
- **How:** Telepad caps the length and the picture size, and maps environments the library lacks (`align*`, `eqnarray`, …).

### image and resvg

- **What:** `image` decodes PNG, JPEG, GIF, WebP and BMP; `resvg` draws SVG.
- **Who:** `telepad-core`; `telepad-gui` uses `image` for the window icon and to hand pictures to
  GPUI, which brings both into the build anyway.
- **Where:** `files/preview.rs` only.
- **When:** a picture is previewed in a file window (#252).
- **Why:** previews are made on a worker thread, never on the UI thread. The size of a picture is
  read from its header first, and a picture over 80 million pixels is refused before decoding;
  SVG is drawn with no resource folder and a link resolver that loads nothing, so a file cannot
  reach other files or the network. Only the `image` features for these five formats are on.

### trash

- **What:** moves files to the Recycle Bin (Windows), the Trash (macOS) or the freedesktop.org
  trash (Linux), and takes them out again (not on macOS).
- **Who:** `telepad-core`.
- **Where:** `files/trash.rs` only, behind `put` and `restore`.
- **When:** a delete on this computer in a file window, and its undo (#255).
- **Why:** each system has its own API for this. Version 5.4.2 leaves an item where it is when the
  Recycle Bin cannot take it, and says why; the plain Windows calls delete it for good instead.
- **Watch:** upstream declared 5.4.2 its last release (no further fixes). It is small and MIT
  licensed; if it has to go, `files/trash.rs` is the only file to change.

### toml

- **What:** a TOML parser (and writer) with serde support.
- **Who:** `telepad-core`.
- **Where:** `security/profiles.rs`.
- **When:** when the Security page loads (#240): the shipped application rules
  (`security/advisories.toml`, compiled in) and the user's `security_rules.toml` next to
  `telepad.db`; also `telepad-check --security`.
- **Why:** rule files are written by hand; TOML is easier to read and comment than JSON, and the
  crate was already in the dependency tree.
- **How:** `toml::from_str` into serde structs; every rule is then checked (id, absolute
  paths, one-line texts, a valid regular expression) before it is used, and a broken local file
  is reported on the Security page while the shipped rules stay in use.

### thiserror

- **What:** derive macro that implements `std::error::Error` and `Display` for an error enum.
- **Who:** `telepad-domain`, `telepad-core`.
- **Where:** `lib.rs` (`OpenError`), `store.rs` (`store::Error`), `config.rs`
  (`ConfigError`), `local_keys.rs` (`KeyError`).
- **When:** whenever opening the workspace, the database, a config or a key file can fail in
  a way the caller must tell apart (for example `OpenError::NewerSchema` gets its own dialog).
- **Why:** typed errors without hand-written boilerplate; no runtime cost.
- **How:** `#[derive(Debug, thiserror::Error)]` with `#[error("…")]` per variant. Simple
  failures elsewhere stay `Result<_, String>`.

### regex

- **What:** the standard Rust regular expression engine (linear time, no catastrophic
  backtracking).
- **Who:** `telepad-domain`, `telepad-core`.
- **Where:** `files/text.rs` (`matcher`, find / replace); `security/` and `seclog.rs`
  (secret masking, IOC STIX patterns, log lines of #239).
- **When:** the editor's find bar with "Regular expression" on, Replace / Replace all, and
  also plain search with whole word / match case (the query is escaped and built as a regex).
- **Why:** users type their own patterns; a linear-time engine cannot hang the app on a large
  file or a bad pattern.
- **How:** `default-features = false` with `std`, `perf` and `unicode`. `RegexBuilder` with
  case-insensitivity as an option, `regex::escape` for plain text, `NoExpand` when the
  replacement must be taken literally. The parsers of collected output do **not** use regex —
  they are plain string splitting, which is faster and easier to test.

### encoding_rs

- **What:** the character-encoding library used by Firefox: decoders and encoders for the
  WHATWG encodings (Windows-125x, ISO-8859-x, KOI8, Shift_JIS, EUC-JP, GBK, GB18030, Big5,
  EUC-KR, …).
- **Who:** `telepad-domain` (it was already in the build through another library).
- **Where:** `files/charset.rs` (`Charset::Other`), used by `files/text.rs` (`decode_with`,
  `encode_as`).
- **When:** the editor opens a file that is not UTF-8 (read as Windows-1252), Reopen with
  Encoding, Save with Encoding (#203).
- **Why:** correct, fast tables for every common legacy encoding without writing them by hand.
- **How:** `decode_without_bom_handling_and_without_replacement` (invalid bytes are an error,
  never silently replaced) and `encode` checked character by character so characters the
  encoding cannot store are listed instead of written as `&#…;`. UTF-8, UTF-16 and ISO-8859-1
  are done in `charset.rs` itself: the WHATWG tables read ISO-8859-1 as Windows-1252 and have
  no UTF-16 encoder.

## Network, TLS and updates

### ureq

- **What:** a small, blocking HTTP client.
- **Who:** `telepad-core`.
- **Where:** `update.rs` (`agent`, check and download).
- **When:** ☰ ▸ Software update…, the automatic update check, `telepad-check --check-update`.
- **Why:** blocking fits our threads (no async runtime to pull in); it is small and uses
  rustls, so no OpenSSL is needed on any platform.
- **How:** an `Agent` with timeouts; the check follows the github.com `releases/latest`
  redirect (the API only as a fallback — it is rate limited per IP, #34). Downloads only from
  `https://github.com/<repo>/releases/download/`. Runs on a runtime thread, never the UI thread.

### semver

- **What:** parsing and comparing Semantic Versioning strings (`0.9.14 < 0.10.0`).
- **Who:** `telepad-domain`, `telepad-core`.
- **Where:** `update.rs` (is the release newer?), `portainer.rs` (`version_ok`, minimum
  Portainer 2.11.0).
- **When:** every update check; every Portainer read.
- **Why:** comparing version strings as text is wrong (`0.10` < `0.9`); semver gets
  pre-releases and ordering right.
- **How:** `semver::Version::parse` / `Version::new` and `>=`.

### self-replace

- **What:** replaces (or deletes) the currently running executable, including on Windows,
  where a running `.exe` cannot simply be overwritten.
- **Who:** `telepad-core`.
- **Where:** `update.rs`.
- **When:** after the user clicks Install in the update window and the signature and SHA-256 checks passed.
- **Why:** doing this correctly on Windows (rename-then-replace, cleanup on next start) is
  fiddly; this crate is the standard solution.
- **How:** `install_executables` replaces `telepad-check` next to the running exe first, then
  `self_replace::self_replace(new)` for the running `telepad`; then relaunch. It never touches
  the data files (`telepad.db`, …).

### zip

- **What:** reading and writing ZIP archives.
- **Who:** `telepad-core`.
- **Where:** `update.rs` (extract the two executables from the release zip);
  `config_bundle.rs` (#226: write / read the Config page's `telepad-config-<date>.zip`:
  `manifest.json`, `config.json`, optional `history.json`; entries over 64 MiB refused); tests in
  `table_export.rs` read the generated `.xlsx` (which is a zip) back.
- **When:** installing an update; Config → Export all… / Import….
- **Why:** releases are published as zips on every platform; one zip carries every setting to
  another computer.
- **How:** `default-features = false`, features `deflate` and `aes-crypto` (#258: AES-encrypted
  zips; ZipCrypto is always there; no other compression methods). Only the two exact executable
  names are taken from the release archive, so no path inside the zip can make it write anywhere
  else. Database files (#244, `db/compress.rs`) write one entry; reading takes one `.sql` / `.csv`
  entry into memory (never extracted to disk), refusing more than the size cap or a ratio above
  1000:1. The file window (#258, `files/archive.rs`) lists entries with `by_index_raw`, extracts
  only after `archive::plan` refused unsafe paths, links, devices and entries over 1000:1, and
  stops any entry that gives more bytes than it declared; the password is passed per extraction
  and never stored.

### tar

- **What:** reading and writing tar archives (the stream format; gzip is `flate2`'s).
- **Who:** `telepad-core`.
- **Where:** `files/archive.rs` (#258): list, extract and create `.tar` / `.tar.gz`.
- **When:** only when the user opens, extracts or compresses an archive in a file window.
- **Why:** tar.gz is how most Linux backups and releases are packed; the crate handles GNU long
  names and PAX headers correctly.
- **How:** `default-features = false` (no `xattr`). Telepad never uses its `unpack`: entries are
  read one by one and written by Telepad's own checked plan through `.telepad-part`, so no path
  from the archive is trusted. New archives are written with `append_data`, one file at a time
  spooled through a temporary file, links left out.

### flate2

- **What:** gzip / DEFLATE streams as `Read` / `Write` (pure Rust through `miniz_oxide`).
- **Who:** `telepad-core`.
- **Where:** `db/compress.rs` (`Sink` writes `GzEncoder`, `read` uses `MultiGzDecoder`).
- **When:** an export or Export database to `.gz`; Import… / Run SQL file… of a gzip file.
- **Why:** `mysqldump | gzip` dumps are the usual way databases travel; a streaming encoder
  writes a dump of any size without holding it in memory.
- **How:** default features (the `miniz_oxide` backend, no C library). It was already in the
  build through the `mysql` driver; #244 made it a direct dependency.

### sha2

- **What:** SHA-256 / SHA-512 hash functions from RustCrypto.
- **Who:** `telepad-domain`, `telepad-core`.
- **Where:** `update.rs` (download check), `authorized_keys.rs` (SHA256 key fingerprints as
  `ssh-keygen -l` shows them), `portainer.rs` (certificate fingerprint pin). A second copy
  `sha2_010` (the 0.10 API, renamed in `Cargo.toml`) is used by `local_keys.rs`, because the
  key crates it works with still use that version.
- **When:** every update install, every key listed on Authorized keys, every Portainer TLS
  connection.
- **Why:** audited, pure Rust, no OpenSSL.
- **How:** `Sha256::digest(bytes)`; the update aborts before anything is replaced if the hash
  differs from the release's signed list.

### minisign-verify

- **What:** checks minisign signatures (Ed25519); it cannot make them.
- **Who:** `telepad-domain`.
- **Where:** `release_sign.rs`; the public keys are in `src/keys/`.
- **When:** every update install, before the download.
- **Why:** small, no dependencies of its own, by the author of minisign, and the signatures can be checked
  by hand with the usual `minisign` program. Releases are signed with `rsign2`, a tool on the
  maintainer's computer that is not part of Telepad.
- **How:** `PublicKey::decode`, `Signature::decode`, `verify(list, signature, false)` (`false`: no
  old-style signatures). Its `from_file` is not used: the domain opens no files.

### notify-rust

- **What:** desktop notifications of the system (Windows toast, macOS Notification Center, D-Bus on
  Linux). MIT / Apache-2.0.
- **Who:** `telepad-core`.
- **Where:** `platform.rs` `notify` only (#256).
- **When:** a copy of 10 seconds or more ends while Telepad is not the window in front.
- **Why:** the three systems have three different APIs.
- **How:** default features (Linux: `zbus`, pure Rust, no `libdbus`), called on its own thread; an
  error is ignored. Telepad registers no application ID on Windows, so the toast appears under
  *Windows PowerShell*.

### md-5

- **What:** the MD5 hash function from RustCrypto (same `digest` 0.11 API as `sha2`).
- **Who:** `telepad-core`.
- **Where:** `files/checksum.rs` (#259): Properties ▸ Checksums of a file on this computer or read
  over SFTP from a host without `md5sum`.
- **When:** only when the user clicks Checksums.
- **Why:** many download pages still publish MD5 next to SHA-256; it is shown for comparison only,
  never used to trust anything.
- **How:** one pass over the file feeds both `Sha256` and `Md5` (`checksum::Hasher`). It was already
  in the build through another dependency; #259 made it a direct one.

### rustls

- **What:** a TLS library in pure Rust.
- **Who:** `telepad-core`.
- **Where:** `portainer.rs` (`tls`, the `Pin` certificate verifier).
- **When:** reading or changing a Portainer that serves HTTPS, through its SSH tunnel.
- **Why:** Portainer usually has a self-signed certificate. We need *trust on first use*: pin
  the certificate the first time, then refuse any other — rustls lets us plug in our own
  `ServerCertVerifier`, and it needs no OpenSSL.
- **How:** `default-features = false` with `ring` (crypto provider), `std`, `tls12`. A
  `ClientConnection` to `127.0.0.1` (the tunnel end) driven by our own small HTTP/1.1 client;
  `Pin` compares the SHA-256 of the server certificate with the stored `fingerprint` and still
  checks the TLS signatures.

### keyring

- **What:** a cross-platform interface to the OS password store: Windows Credential Manager,
  macOS Keychain, the Secret Service on Linux.
- **Who:** `telepad-core`.
- **Where:** `db/secret.rs` (`load_in` / `save_in` / `forget_in`), used by the database
  browser and by `portainer.rs` (`load_token` / `save_token` / `forget_token`).
- **When:** connecting to a database with "Save password", saving a Portainer API token,
  removing a connection or Portainer.
- **Why:** secrets must never be written to `telepad.db` or any file we own; the OS store is
  encrypted per user and survives updates.
- **How:** `keyring::Entry::new(service, key)` with services "Telepad database" and "Telepad
  Portainer"; `NoEntry` is treated as "not saved". The Remote Desktop password is a separate
  case: it must be readable by `mstsc`, so it is written with `windows-sys` (see below).

## Databases

### mysql

- **What:** a synchronous MySQL / MariaDB client in pure Rust.
- **Who:** `telepad-core`.
- **Where:** `db/client.rs` (`Session` for MySQL).
- **When:** opening a MySQL / MariaDB database window on a host (or My Computer).
- **Why:** pure Rust, blocking (fits one worker thread per window), supports transactions and
  cancelling a running query (`KILL QUERY` from a second connection).
- **How:** `default-features = false`, feature `minimal-rust` (no native TLS, no compression
  — the connection already goes through the `ssh -N -L` tunnel). `OptsBuilder` to
  `127.0.0.1:<tunnel port>`, `Queryable`, `TxOpts` for grid edits in one transaction.

### postgres

- **What:** the synchronous PostgreSQL client (a blocking wrapper over `tokio-postgres`).
- **Who:** `telepad-core`.
- **Where:** `db/client.rs` (`Session` for PostgreSQL).
- **When:** opening a PostgreSQL database window.
- **Why:** the standard Rust PostgreSQL driver, with error positions (`ErrorPosition`) so the
  SQL editor can point at the failing token.
- **How:** `postgres::Client::connect` to the tunnel end without TLS (the tunnel is SSH),
  `cancel_token()` for Cancel, transactions for edits and imports.

## Files and exports

### csv

- **What:** a fast, RFC 4180 CSV reader and writer.
- **Who:** `telepad-core`.
- **Where:** `db/io.rs` (database table export and CSV import).
- **When:** exporting a database table to CSV, importing a CSV into a table.
- **Why:** correct quoting of commas, quotes and new lines in cell values; streaming, so large
  tables do not have to fit in memory.
- **How:** `csv::WriterBuilder` into `<name>.telepad-part`, renamed when complete. The small
  in-memory table exports (`table_export.rs`) and the history CSV write their own lines and
  defuse formula cells (#111).

### calamine

- **What:** a reader for Excel (`.xlsx`, `.xls`, `.xlsb`) and OpenDocument (`.ods`)
  spreadsheets.
- **Who:** `telepad-core`.
- **Where:** `db/io.rs` (`read_import`).
- **When:** importing an Excel file into a database table (#139).
- **Why:** pure Rust, reads every common spreadsheet format, no Excel installation needed.
- **How:** `open_workbook_auto(path)` (format from the file), `worksheet_range_at(0)` (first
  sheet), first row as headers, cells as text for the column mapping and the row preview.

### rust_xlsxwriter

- **What:** a writer for Excel `.xlsx` files.
- **Who:** `telepad-core`.
- **Where:** `db/io.rs` (database table export), `table_export.rs` (`to_xlsx`, any table's
  right-click Export Excel).
- **When:** Export ▸ Excel from any table, or Excel export of a database table.
- **Why:** real Excel files (bold frozen header, autofilter, numbers as numbers) rather than
  CSV that Excel guesses at.
- **How:** feature `constant_memory` (rows are streamed to disk, so a big database export does
  not hold the whole sheet in memory). Only plain numbers become numeric cells; everything
  else stays text, so values like `007` or `1e5` keep their meaning.

### pdf-writer, ttf-parser and miniz_oxide

- **What:** `pdf-writer` writes PDF objects at a low level; `ttf-parser` reads TrueType /
  OpenType font tables; `miniz_oxide` is a pure-Rust zlib compressor.
- **Who:** `telepad-core`.
- **Where:** `table_export.rs` (`pdf::to_pdf`); `miniz_oxide` also in `security/helper.rs`
  (`gzip`).
- **When:** Export ▸ PDF from any table; Set up security read access… (#236: the setup script
  with the helper travels gzip + base64 so it fits a Windows command line).
- **Why:** a small PDF with exactly the UI's fonts (so every character, arrow and icon prints
  the same as on screen) without a PDF engine, a browser or a system font lookup.
- **How:** the GUI passes its fonts (`Window::pdf_fonts`, in `telepad-gui/src/core.rs`: Ubuntu Light,
  Hack, Phosphor). `ttf-parser` gives glyph ids and widths for each character (first font that has
  it; `telepad-gui` also makes the icons of its menus with it), `pdf-writer` writes A4 / landscape pages with the header repeated, embedded
  CID fonts with a ToUnicode map (text can be copied out of the PDF), and `miniz_oxide`
  compresses the font and page streams.

## Keys and cryptography

### ssh-key

- **What:** RustCrypto's reader / writer for OpenSSH private and public keys (including
  encrypted `bcrypt-pbkdf` keys) and certificates.
- **Who:** `telepad-core`.
- **Where:** `local_keys.rs` (My keys); test helpers in `authorized_keys.rs`.
- **When:** My keys lists, inspects, converts or protects a key; Authorized keys needs the
  public key of a private key that has no `.pub` file (#126).
- **Why:** the OpenSSH format is the hub every conversion goes through.
- **How:** features `std`, `ed25519`, `p256`, `p384`, `rsa`, `encryption`, `getrandom`.
  `PrivateKey::from_openssh`, `decrypt`, `encrypt`, `to_openssh`, `public_key().to_openssh()`.
  RSA keys are converted with our own `to_rsa`, because ssh-key 0.6.7 passes `p` twice.

### RustCrypto key and cipher crates

All in `telepad-core/src/local_keys.rs`, used when **My keys** loads, converts or generates a
key in a format other than plain OpenSSH (#101, #107). They are pure Rust (no OpenSSL) and
from the same audited RustCrypto family, so their types work together. Secret bytes are held
in `zeroize::Zeroizing` so they are wiped from memory when dropped.

| Crate | What it is | How Telepad uses it |
|---|---|---|
| `rsa` (`pem`) | RSA keys | PKCS#1 / PKCS#8 RSA keys, building keys from their numbers |
| `ed25519-dalek` (`pkcs8`, `pem`) | Ed25519 keys | Ed25519 in PKCS#8, PKCS#12 and JWK |
| `p256`, `p384` (`pkcs8`, `pem`) | NIST P-256 / P-384 elliptic curve keys | ECDSA keys in SEC1, PKCS#8, JWK |
| `pkcs8` (`encryption`, `pem`, `std`) | PKCS#8 containers | plain and password-encrypted `BEGIN PRIVATE KEY` / `BEGIN ENCRYPTED PRIVATE KEY` |
| `sec1` (`pem`, `std`) | SEC1 EC key format | `BEGIN EC PRIVATE KEY` |
| `aes`, `cbc` | AES block cipher, CBC mode | decrypting / encrypting PuTTY `.ppk` private blobs (`aes256-cbc`) |
| `argon2` | Argon2 key derivation | PPK v3 passphrase → key (Argon2id / i / d) |
| `hmac`, `sha1` | HMAC, SHA-1 | PPK v2 (HMAC-SHA1) and v3 (HMAC-SHA256) MAC checks; PPK v2 key derivation |
| `base64` | Base64 | PPK and JWK bodies, public key blobs |
| `rand_core` (`getrandom`) | OS random numbers | salts and IVs when writing an encrypted key |
| `zeroize` | memory wiping | `Zeroizing<Vec<u8>>` for private blobs and derived keys; `Zeroizing<String>` inside `telepad-domain`'s `secret::Secret` (#301) |

The workspace `Cargo.toml` builds these with `opt-level = 3` even in debug builds, because key
derivation (Argon2, bcrypt-pbkdf, scrypt) and big-number maths are very slow unoptimised.

### p12-keystore

- **What:** reader / writer for PKCS#12 keystores (`.p12`, `.pfx`).
- **Who:** `telepad-core`.
- **Where:** `local_keys.rs`.
- **When:** importing a `.p12` / `.pfx` in My keys, or converting a key to PKCS#12.
- **Why:** a common format for keys exported from Windows and Java tools; pure Rust.
- **How:** `KeyStore::from_pkcs12(bytes, passphrase, Pkcs12ImportPolicy::Relaxed)` to read;
  the private key is then handled as PKCS#8.

### pgp

- **What:** an OpenPGP implementation in pure Rust (rPGP).
- **Who:** `telepad-core`.
- **Where:** `local_keys.rs` (`openpgp` module).
- **When:** importing an armoured or binary OpenPGP secret key in My keys, or exporting a key
  as OpenPGP (#107).
- **Why:** lets a GnuPG authentication key be used for SSH and the other way round without
  GnuPG installed.
- **How:** `openpgp::import` parses the secret key, unlocks it with the passphrase and turns
  the key material into an OpenSSH `PrivateKey`; `openpgp::export` (Convert ▸ OpenPGP) builds an
  armoured OpenPGP secret key from one.

## Platform

### sysinfo

- **What:** cross-platform system information: CPU, memory, disks, network interfaces,
  processes, temperature sensors.
- **Who:** `telepad-core`; everything but the `disk` feature on **Windows only**
  (`[target."cfg(windows)".dependencies]`).
- **Where:** `local.rs` (`collect` for My Computer, #129).
- **When:** the My Computer page is open on Windows, or `telepad-check --local` runs there.
- **Free space** (#250): the `disk` feature alone, on every platform, gives the status row of
  the file windows the free space of this computer's drives (`files::local_space`).
- **Why:** Windows has no POSIX `sh` to run `script.sh`; sysinfo reads the same facts through
  Windows APIs. On Linux / macOS the normal script is run locally instead, so the crate is not
  needed for them there.
- **How:** `default-features = false` with `component`, `disk`, `network`, `system`. Two CPU
  samples `MINIMUM_CPU_UPDATE_INTERVAL` apart for usage; process names for the listening ports
  from `netstat -ano`. Results are filled into the same `HostReport` as a remote host. Its
  temperature list (ACPI thermal zone) is only the last fallback for sensors (#193, see
  [wmi](#wmi)).

### wmi

- **What:** a safe Rust client for WMI (Windows Management Instrumentation) queries, built on
  the `windows` crate that `sysinfo` already uses; it initialises COM for the calling thread.
- **Who:** `telepad-core`, **Windows only**.
- **Where:** `local/sensors.rs` (`wmi_read::lhm`, `wmi_read::thermal_zone_probe`, #193).
- **When:** each My Computer read on Windows (page open, live interval, Refresh,
  `telepad-check --local`).
- **Why:** the direct ACPI thermal-zone query (below), and LibreHardwareMonitor: if the user
  happens to run it (Telepad never needs, suggests, installs or starts it — owner decision on
  #193), it publishes CPU, board, fan, drive and GPU sensors of every vendor in the WMI namespace `root\LibreHardwareMonitor`, readable without
  administrator rights. And the direct ACPI thermal-zone query returns the WMI error code
  `sysinfo` hides, which tells "needs administrator" (`WBEM_E_ACCESS_DENIED`) from "this PC
  publishes none" (`WBEM_E_NOT_SUPPORTED`) for the note under **Sensors**. Calling COM ourselves
  would mean more `unsafe` code.
- **How:** `default-features = false` (no `chrono`). `WMIConnection::with_namespace_path` and
  `raw_query` into small `serde` structs (`Sensor`: Name, SensorType, Value, Parent; `Hardware`:
  Identifier, Name). A missing namespace (LibreHardwareMonitor not running) simply gives no
  rows and no message. Read-only: only `SELECT` queries, nothing is installed, started or
  written.

### windows-sys

- **What:** Microsoft's raw Rust bindings to the Win32 API.
- **Who:** `telepad-core`, **Windows only**.
- **Where:** `platform.rs` (`CredWriteW`, `CredReadW`, `CredDeleteW`; `storage_property`:
  `CreateFileW`, `DeviceIoControl`, `CloseHandle`; `run_shown`: `ShellExecuteExW`,
  `WaitForSingleObject`, `GetExitCodeProcess`, `CoInitializeEx`).
- **When:** saving, checking or removing a Remote Desktop password for a host (#108);
  reading drive names and temperatures for My Computer's Sensors (#196); starting a program's
  own uninstaller (#332), and `dism` as administrator for a Windows feature (#333).
- **Why:** `mstsc` only reads credentials stored as `TERMSRV/<host>` domain passwords;
  `keyring` writes generic credentials, so we call the API directly. Drive temperatures are
  only published through `IOCTL_STORAGE_QUERY_PROPERTY`; no safe crate wraps it. Only the
  Windows shell can ask for administrator rights for another program (`std::process` fails with
  "requires elevation").
- **How:** features `Win32_Foundation`, `Win32_Security_Credentials`, `Win32_Storage_FileSystem`,
  `Win32_System_IO`, `Win32_System_Ioctl`, `Win32_System_Com`, `Win32_System_Registry` (part of
  `SHELLEXECUTEINFOW`), `Win32_System_Threading`, `Win32_UI_Shell`, `Win32_UI_WindowsAndMessaging`. This is the **only `unsafe` code in Telepad**,
  kept small and in `platform.rs`, each call commented. The password is written, its
  existence checked, or deleted — never read back. Drives are opened with no read or write
  access, queried, and the handle closed at once.

## Build

### winresource

- **What:** a build-script helper that compiles a Windows resource file into an executable.
- **Who:** `telepad-gui`, build dependency, **Windows only**.
- **Where:** `crates/telepad-gui/build.rs`.
- **When:** every Windows build of `telepad.exe`.
- **Why:** so Explorer, the taskbar, the Start menu and the installer show the Telepad icon and
  product name.
- **How:** `WindowsResource::new().set_icon("assets/icon/telepad.ico")` plus `ProductName`,
  `FileDescription`, `LegalCopyright`; a failure panics, so a release never ships without the
  icon.
