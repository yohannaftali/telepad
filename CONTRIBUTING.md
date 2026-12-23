# Contributing to Telepad

Issues and pull requests are welcome. This page covers building from source, the
rules every change keeps, and how releases are made. The architecture and full list
of conventions are in [AGENTS.md](AGENTS.md) (written for humans and coding agents alike);
how the code works — the Model–View–Update core, the GPUI window and table components, the
editor, and how Telepad authorizes against hosts, databases and Portainer — is walked through
in the [developer guide](docs/DEVELOPER_GUIDE.md).

## Reporting a bug

Open an [issue](https://github.com/yohannaftali/telepad/issues) with
the Telepad version (bottom bar), your OS, what you did and what you saw. For a wrong
or missing value, include the output of `telepad-check <alias> --json` and of the matching
command on the host (`df -Pk`, `cat /proc/meminfo`, `docker ps`, …). **Remove host names,
IP addresses and anything private before posting.** Security problems: see
[SECURITY.md](SECURITY.md) instead of a public issue.

## Making a change

1. Fork the repository and create a branch, e.g. `fix/disk-units` or `feat/zfs-pools`.
2. Read [`AGENTS.md`](AGENTS.md): architecture, data flow and the rules every change must
   keep (they apply to humans and coding agents alike). The most important ones:
   - nothing Telepad runs may change a remote host;
   - views only read the model and send messages; `update()` in `telepad-app` is the only
     place state changes (with a test), and `telepad-runtime` is the only place that does I/O;
   - the UI thread never runs ssh or network calls;
   - values, rules and parsers in `telepad-domain` (no I/O), what reads or writes in `telepad-core`;
   - OS-specific code only in `crates/telepad-core/src/platform.rs`;
   - no `unwrap()`/`expect()` on anything that depends on a host, the config or the network.
3. A new metric is a new `===SECTION===` in `crates/telepad-core/src/script.sh` (POSIX `sh`,
   BusyBox-safe, every command guarded) + a parser in `crates/telepad-domain/src/parse.rs` + a
   fixture test in `crates/telepad-domain/tests/fixtures/` + its place in a view under
   `crates/telepad-gui/src/views/`.
4. Use documentation addresses (`192.0.2.0/24`, `198.51.100.0/24`) and made-up host
   names in tests and fixtures, never real inventory.
5. Before you push:

   ```sh
   cargo fmt --all
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   ```

6. Open a pull request against `main` describing what changed and how you tested it
   (which OS, which kinds of hosts). Use [Conventional Commits](https://www.conventionalcommits.org)
   for commit messages: `feat(collector): …`, `fix(ui): …`, `docs: …`.

CI runs the same checks on Windows, Linux and macOS for every pull request.

## Building from source

### Prerequisites

| Platform | Install |
|---|---|
| All | Current stable Rust via [rustup](https://rustup.rs) |
| Windows | **Visual Studio Build Tools** with *Desktop development with C++* (the MSVC linker and C compiler for the bundled SQLite and TLS code); use the default `x86_64-pc-windows-msvc` toolchain |
| Debian / Ubuntu | `sudo apt install build-essential pkg-config clang cmake libfontconfig-dev libxkbcommon-dev libxkbcommon-x11-dev libxcb1-dev libwayland-dev` |
| Fedora | `sudo dnf install gcc gcc-c++ pkgconf-pkg-config clang cmake fontconfig-devel libxkbcommon-devel libxkbcommon-x11-devel libxcb-devel wayland-devel` |
| macOS | Xcode Command Line Tools: `xcode-select --install` |

### Build and run

```sh
git clone https://github.com/yohannaftali/telepad.git
cd telepad
cargo build --release                       # target/release/telepad and telepad-check
cargo run --release --bin telepad           # start the GUI
cargo run --release --bin telepad-check -- --json
```

Debug builds (`cargo run --bin telepad`) keep a console window on Windows; release builds do not.

### Package a release zip

```sh
pwsh scripts/package-windows.ps1     # Windows: dist/telepad-<version>-windows-x86_64.zip + .sha256
sh scripts/package-unix.sh           # macOS / Linux: dist/telepad-<version>-<os>-<arch>.zip + .sha256
sh scripts/package-unix.sh x86_64-apple-darwin   # cross-build for another target
```

Each zip contains both programs, a `README.txt`, `config.example` and the licences. The
`<os>-<arch>` part must match `std::env::consts::{OS, ARCH}` of the build: that is what the
in-app updater looks for.

### App icon

The icon is drawn by `scripts/make-icon.py` (Pillow, plain shapes) into
`crates/telepad-gui/assets/icon/`. Change the script and run `python scripts/make-icon.py` to
regenerate the PNG, `.ico` and `.icns`; commit the generated files.

## Releasing (maintainers)

1. Bump `version` in `Cargo.toml` and add an entry to `CHANGE_HISTORY.md`.
2. Commit, push to `main`, wait for CI to pass.
3. Push a tag that matches the version:

   ```sh
   git tag v0.4.1
   git push origin v0.4.1
   ```

4. When the **Release** workflow has made the draft, sign and publish it on your own computer
   (asks for the passphrase of the release key once):

   ```sh
   pwsh scripts/sign-release.ps1 0.4.1
   ```

The **Release** workflow tests and builds every platform (`windows-x86_64`, `linux-x86_64`,
`linux-aarch64`, `macos-aarch64`, `macos-x86_64`), checks each zip, and puts all of them
with their `.sha256` files and the list `SHA256SUMS` in one **draft** release, which nobody else sees.
`sign-release.ps1` downloads the draft, compares every file with the list, signs the list
(`SHA256SUMS.minisig`) and publishes; running apps offer the update on their next check and install
it only with a valid signature.
A pull request that changes the release files runs the same builds as a dry run.

### Release keys (#316)

Releases are signed with a [minisign](https://jedisct1.github.io/minisign/) Ed25519 key
(`cargo install rsign2 --version 0.7.0 --locked`). Two public keys are built into Telepad
(`crates/telepad-domain/src/keys/`): the release key and a spare one. Their private keys are made once
with `pwsh scripts/signing-keys.ps1 -SpareFolder <USB stick>`, each with its own passphrase; the
release key stays in `~/.telepad-signing` of the maintainer's computer, the spare key offline. They
never go into the repository, a GitHub secret or a log.

- **The release key is lost or stolen:** make a new pair, put its public key in `release.pub`, and sign
  that release with the spare key (`sign-release.ps1 <version> -Key <spare key>`): installed versions
  know the spare key and learn the new one with the update. If it was stolen, say so in a security
  advisory: installed versions trust the old key until they are updated.
- **The spare key is lost:** replace `release-spare.pub` in the next release, signed as usual.
- **Both are lost:** users have to download the next version by hand.
- **A fork** that publishes its own builds puts its own public keys in the two files.

## License of contributions

Unless you explicitly state otherwise, any contribution you submit for inclusion in this
work, as defined in the Apache-2.0 license, is dual licensed under MIT OR Apache-2.0,
without any additional terms or conditions.
