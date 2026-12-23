<img src="crates/telepad-gui/assets/icon/telepad.png" width="96" height="96" alt="Telepad icon" align="right">

# Telepad

A small desktop infrastructure monitor written in Rust. Telepad logs in to your
hosts with the **system OpenSSH client** and the keys you already use, runs a
**read-only** POSIX shell script, and shows per host (everything in one window: a page
sidebar on the left, pages as windows inside Telepad that can be moved, resized,
minimized, maximized, tabbed and arranged, kept in named workspaces like MikroTik WinBox):

- OS name and logo, kernel, architecture, uptime
- CPU model, cores, usage %, load average
- Memory and swap capacity vs usage
- Disk capacity vs usage per mount
- Temperatures and fan speeds (hwmon/thermal; BMC via `ipmitool` on physical servers;
  NVIDIA cards via `nvidia-smi`; on Windows also drive temperatures when Windows allows it)
- Graphics cards: name, driver, VRAM size and use, GPU load and power
- IP addresses and listening ports
- Docker containers and compose stacks: image, state, container IP per network, published ports
- **Open SSH** (a terminal logged in to the host), **Copy ssh command**, and **Open RDP**
  for Windows hosts without SSH
- **My Computer**: the same page for the PC Telepad runs on (system, maintenance, usage,
  disks, network, ports, sensors, Docker), without SSH; on Windows also Windows Update,
  antivirus definitions, Windows Security (virus & threat protection, firewall, app & browser
  control) and the installed applications; **Open Terminal**, **Open files…** with this
  computer on both sides, and its local MariaDB / MySQL / PostgreSQL
- **Security**: findings of every host from the same read-only read — sensitive services on
  all interfaces, the mail queue, host audit results (your cron scripts, Lynis), new startup
  entries and SSH keys of every account against an approved state, processes that hide what
  they are, reverse-shell-like connections, risky sudo rules, firewall drift, changed package
  files, web shells and known-unsafe application settings, password spraying and injection
  attempts in the logs; accept or approve with a note; a central IOC list (CSV / STIX import)
  matched every round, and **Hunt** to search every host for it. Root-only reads use an
  optional, argument-less, read-only helper you install from a terminal
- **Certificates**: every TLS certificate the hosts serve (each port and name, STARTTLS, container
  ports) and keep in files (Let's Encrypt, acme.sh, mail suites, Nginx Proxy Manager): kind
  (Let's Encrypt, the vendor, self-signed, private CA), expiry with a flag on the Hosts table,
  wrong names, broken chains, ports serving different certificates, and renewed certificates that
  were never deployed
- **Config**: every file Telepad keeps its settings in, the settings as a form or one JSON
  document, and **Export all…** / **Import…** of every setting as one zip to move Telepad to
  another computer (never a password, token or key)
- **Groups** and **Clusters**: optional, independent labels for your hosts (a host can be in
  group *Office* and cluster *Web*); each has a "Hosts - [name]" page like the Hosts page
- **Portainers**: register your Portainer servers (API token in the OS password store) and see
  each one's environments, stacks and containers through an SSH tunnel to its host; start,
  stop, delete and edit stacks (compose file and variables) and run container actions
- **Open files…**: a WinSCP-style file window per host, this computer on the left and the host
  on the right; upload / download with drag and drop, overwrite questions and progress,
  over SFTP (scp when the host has no SFTP server, rsync when both sides have it); new
  folder / file, rename, delete, properties and permissions on both sides; compare the two
  folders, synchronize them (preview first), diff two files side by side, transfer settings
  (text / binary, new and updated only, excluded folders); a VS Code-like
  editor (tabs, syntax colours, find / replace, line endings kept, changed-on-host check)
- **Authorized keys**: the keys in each host's `authorized_keys`, by server or by key,
  and add or revoke one SSH public key on many hosts at once; **My keys** lists the key
  pairs on this computer, generates new ones (`ssh-keygen`, Ed25519 by default) and converts
  them between OpenSSH, PuTTY `.ppk`, PEM, PKCS#8, PKCS#12, JWK, DER and OpenPGP (GPG)
- **Log info**: per host, who logged in over SSH, with which key, from where and when
  (the host's systemd journal, read without sudo; one table with sort, filters and pages),
  with a terminal to give the login user journal access (`systemd-journal`) or take it away
- **Host Management**: add, import (OpenSSH config, JSON, pasted text) and export hosts;
  Telepad's hosts next to `~/.ssh/config` (or another config file); copy, edit or delete
  per host, merge / replace / sync, with a preview and a backup before the file is written
- **Open database…**: a HeidiSQL-style window for MariaDB / MySQL / PostgreSQL in a
  container or on the host, through the SSH login (tree, data grid with editing, queries,
  table structure); passwords optionally in the system password store; a **SQL log** of
  everything that changed data or structure, like HeidiSQL
- **History** of every upload, download and file change per host, kept for 90 days
- **Remote Desktop settings** per host (screen, user, drives, gateway …) saved in Telepad,
  imported from / exported to `.rdp` files, used by **Open RDP**
- **Workspaces** bring back their file, editor and database windows, and ask before
  anything unsaved is thrown away; uploads and downloads keep running across workspaces

No agent is installed on the hosts, and monitoring never changes anything on them. The
only changes are actions you start and confirm yourself (Docker actions, BMC setup,
Authorized keys, database edits, file copies). There is no server
and no web UI: it is one portable desktop app plus a headless `telepad-check`.

![Telepad: the Hosts page with the page sidebar](docs/images/hosts-dark.png)

<sub>Screenshots use made-up host names and documentation addresses.</sub>

### How it works

```mermaid
flowchart LR
    subgraph pc["Your computer"]
        tp["Telepad<br/>(one window)"]
        ssh["OpenSSH client<br/>ssh · sftp · scp"]
        db1[("telepad.db<br/>hosts, settings,<br/>RDP settings")]
        db2[("preference.db<br/>workspaces")]
        db3[("history.db<br/>transfers, SQL log")]
        db4[("update.db<br/>update strategy,<br/>last known info")]
        tp --> db1 & db2 & db3 & db4
        tp --> ssh
    end
    subgraph hosts["Your hosts (nothing installed)"]
        h1["Linux / BSD / NAS<br/>read-only sh script"]
        h2["Databases<br/>through an SSH tunnel"]
        h3["Windows<br/>Remote Desktop"]
    end
    ssh -- "read-only, on the Update Strategy" --> h1
    ssh -- "only when you open them" --> h2
    tp -. "mstsc / Windows App / xfreerdp" .-> h3
```

| Telepad … | … never |
|---|---|
| reads the hosts with your own `ssh` login and keys | installs an agent or changes a host while monitoring |
| changes something only after you saw it and confirmed (Docker action, key, SQL, file copy) | runs `sudo` in the background (only `sudo -n`, which never asks) |
| keeps its data in three files next to each other | sends anything anywhere except to your hosts and, for updates, GitHub |
| stores database passwords in the system password store, if you say so | stores a password in its own files |

Releases are built for Windows (x86_64), macOS (Apple silicon and Intel) and Linux
(x86_64 and ARM64). Windows is the first target; on macOS and Linux the desktop parts
(terminal launch, RDP) are less tested.

## Install

### Windows (installer)

1. Download `telepad-<version>-windows-x86_64-setup.exe` from
   [Releases](https://github.com/yohannaftali/telepad/releases) and run it. It installs for
   your user only (no administrator rights) to `%LOCALAPPDATA%\Programs\Telepad` and adds a
   Start-menu entry; uninstall it in **Settings → Apps**.
2. Start **Telepad** from the Start menu.

Your hosts and settings live in `%APPDATA%\Telepad\telepad.db` (workspaces in
`preference.db`, the update strategy and last known host info in `update.db` next to it),
and uninstalling keeps them. To import an existing OpenSSH config on the first start, put it there as `config`, or
use **Host Management → Import → From ~/.ssh/config**.

### Windows (portable zip)

1. Download `telepad-<version>-windows-x86_64.zip` from
   [Releases](https://github.com/yohannaftali/telepad/releases). Optionally compare it
   with the `.sha256` file next to it:
   `Get-FileHash telepad-*.zip -Algorithm SHA256`. Releases are signed; how to check the
   signature by hand is in [SECURITY.md](SECURITY.md).
2. Unzip it anywhere you can write to, for example `C:\Tools\telepad\`.
3. Run `telepad.exe`.

Nothing is installed in the system; delete the folder to remove Telepad. Because of the
`portable` file in the zip, the database and generated ssh config are created next to the
exe, so the folder must be writable
(`Program Files` is not a good place).

Both are updated from inside the app ([Updates](docs/USER_MANUAL.md#updates)). Windows may
show a SmartScreen warning the first time because the files are not code-signed:
choose **More info → Run anyway**.

### macOS

1. Download `telepad-<version>-macos-aarch64.dmg` (Apple silicon) or
   `telepad-<version>-macos-x86_64.dmg` (Intel) from
   [Releases](https://github.com/yohannaftali/telepad/releases), open it and drag
   **Telepad** to **Applications**.
2. Telepad is not notarized by Apple, so the first start is blocked. Either right-click
   Telepad in Applications → **Open** → **Open**, or run once in Terminal:

   ```sh
   xattr -dr com.apple.quarantine /Applications/Telepad.app
   ```

3. Start Telepad from Applications or Launchpad. **Open SSH** uses Terminal.app.

Hosts and settings live in `~/Library/Application Support/Telepad/telepad.db` (workspaces
in `preference.db`, the update strategy in `update.db` next to it); put an
OpenSSH config there as `config` to import it on the first start, or use
**Host Management → Import → From ~/.ssh/config**. A portable zip (`telepad-<version>-macos-<arch>.zip`)
is also published; it keeps its data next to the program and needs the same `xattr` step
for its folder.

### Linux

1. Download `telepad-<version>-linux-x86_64.zip` or `telepad-<version>-linux-aarch64.zip`
   from [Releases](https://github.com/yohannaftali/telepad/releases) and unzip it somewhere
   you can write to, e.g. `~/.local/opt/`.
2. Start `./telepad`. It runs on X11 and Wayland; file dialogs use the XDG desktop portal
   (`xdg-desktop-portal`, present on GNOME and KDE desktops). **Open SSH** uses the first
   terminal it finds: `x-terminal-emulator`, `gnome-terminal`, `konsole`, `xfce4-terminal`,
   `alacritty`, `kitty` or `xterm`.

The Linux builds are made on Ubuntu 22.04 and need glibc 2.35 or newer.

On every platform the folder must stay writable: `telepad.db`, `preference.db`, `history.db` and
`update.db` are created next to the program, and in-app updates replace the programs in place.

### With Cargo (any platform)

```sh
cargo install --git https://github.com/yohannaftali/telepad --locked telepad-gui telepad-check
```

This builds and installs `telepad` and `telepad-check` into `~/.cargo/bin`. See
[Building from source](CONTRIBUTING.md#building-from-source) for the prerequisites. When installed this way,
pass `--db <path>` (or set `TELEPAD_DB`) so the database does not live in `~/.cargo/bin`
(`preference.db` and `update.db` go next to it; `--prefs <path>` / `TELEPAD_PREFS` and
`--update-db <path>` / `TELEPAD_UPDATE_DB` put them elsewhere),
and update with the same `cargo install` command instead of the in-app updater.

### Requirements on your PC

- The OpenSSH client: Windows 10/11 ship it at `C:\Windows\System32\OpenSSH\ssh.exe`
  (Settings → Optional features → *OpenSSH Client* if it is missing); macOS and Linux have `ssh`.
- **Key-based** SSH access to your hosts. Password logins are not supported: Telepad
  never shows a password prompt, it reports "authentication failed" instead.
- Windows Terminal is recommended for **Open SSH** (otherwise a console window opens).
- Linux: an X11 or Wayland desktop with fontconfig and `libxkbcommon-x11` (on every common desktop).
  A graphics card is not needed: without Vulkan Telepad draws through X11 / XWayland with OpenGL (Mesa),
  also in software (virtual machines).

### Requirements on the hosts

Nothing to install. The collection script uses POSIX `sh` and common tools
(`/proc`, `df`, `ip`/`ifconfig`, `ss`/`netstat`, `docker`), each guarded, so BusyBox
systems and NAS devices work and missing tools only hide that section.

## Quick start

1. Put your OpenSSH client config next to `telepad.exe` and name it `config`, or start
   with an empty list. A minimal entry:

   ```
   # Web server in rack 2          <- shown as the description
   Host web01
     HostName 192.0.2.10
     User admin
     IdentityFile ~/.ssh/id_ed25519
   ```

2. Start Telepad. On the first start the hosts from `config` are imported into
   `telepad.db`, and every host is checked once. No config? Open **Host Management** in
   the sidebar and use **Add host…** or **Import → From ~/.ssh/config**.
3. The **Hosts** page shows every host: status, OS, CPU, memory, disks, Docker. Click a
   row for the host's own window (details, sensors, ports, containers).
4. **Right-click** a host for its menu: **Open SSH** (a terminal logged in to it),
   **Files** (copy files to and from it, edit them), its databases, Edit, Clone, Delete.

![Right-click menu of a host](docs/images/host-menu.png)

## Using Telepad

Telepad is one window. The **sidebar** on the left opens pages; each page opens as a window
**inside** Telepad, maximized at first, that you can move (drag its title), resize (drag its right or bottom
edge), minimize (**−**, it waits in a strip at the bottom), maximize (corners out, or
double-click the title) and close (**×**). Put two pages in one window as tabs with the
**⧉** button; the **▯** button folds the sidebar to icons.

The **top bar** holds the tools for those windows:

- **Workspace** (`<own>` at first): saved sets of windows with their places, like MikroTik
  WinBox. **Add…** keeps the windows that are open now under a name, picking a workspace
  closes the current windows and opens its own, the trash icon deletes one, and `<none>`
  closes every window. Changes are saved automatically in `preference.db`.
- **Window picker**: the window in front and how many are open; click it for the list of
  every open window — type to search, Enter brings that window to the front.
- **Arrange**: **Tile** side by side, **Stack** as a cascade, **Minimize all**, **Restore all**.
- **☰**: **Settings → Theme** (System / Light / Dark), **Update Strategy…** (pause all hosts
  or single ones — also from a host's page or right-click menu — and which checks run
  by themselves and how often: ping 30 s, live metrics 1 min, addresses / ports / pending
  updates 6 h, OS info 1 day by default; saved in `update.db`, which also keeps each host's
  last known OS and updates so a restart shows them at once) and **Software update…**.

![The workspace list: <none>, <own>, Save and Add…](docs/images/workspaces.png)

| Page | What you do there |
|---|---|
| **Groups**, **Clusters** | Your host groups and clusters (plus Ungrouped / No cluster): add, rename, describe, reorder, delete; click one for its "Hosts - [name]" page, **Add hosts…** to move hosts in |
| **Hosts** | All hosts as a table or cards. Search box at the top; click a header to sort; columns fit the page by themselves (drag a border to set a width, double-click it for automatic again). Group / Cluster columns (click one to open that group / cluster). Click a row to open the host, right-click for its menu (incl. Group / Cluster) |
| **Docker / Podman** | Every container of every host, grouped by compose stack, with start / stop / logs / shell actions (each one shown and confirmed in a terminal) |
| **Kubernetes**, **Docker Swarm** | The clusters found on your hosts: nodes, workloads, services, problems |
| **Portainers** | Your Portainer servers: add / edit / delete with an API token, status and version; click one for its environments, stacks and containers; start, stop, delete and edit stacks (compose file, variables, Update) and run container actions (the risky ones ask first) |
| **Authorized keys** | Who can log in with which SSH key: by server or by key, grouped by the `#` comment lines in `authorized_keys`. Add or revoke a key on many servers at once (you type `add` / `revoke` to confirm), or edit the file |
| **Host Management** | **Add host…**, **Import** (from a file, `~/.ssh/config` or pasted text) and **Export…**; compare Telepad's hosts with `~/.ssh/config` and copy, edit or delete hosts on either side |
| **Config** | Every file Telepad keeps its configuration in; edit the settings as a form or as one JSON document (previewed, backed up, then applied); **Export all…** / **Import…** every setting as one zip to move Telepad to another computer (never a password, token or key) |

![Authorized keys, by server](docs/images/authorized-keys.png)

**Buttons tell you what they do by colour:** red deletes or revokes, yellow edits, green
adds, amber opens a session (SSH / RDP). **☰ → Theme** switches System / Light /
Dark:

![The Hosts page in the light theme](docs/images/hosts-light.png)

### A tour

**Groups and clusters.** Put hosts into groups (where they are, who owns them) and,
separately, clusters (what they serve together). Each one has a page with its own Hosts
table; click a host's group or cluster anywhere to open it.

![Groups: description, number of hosts, how many are down or flagged](docs/images/groups.png)

**Every table works the same way**: sort by a click on the title, a filter box above each
column (`>80%`, `=Data`, `!NULL`), a funnel that lists the column's values to pick one, and a
right-click menu with Filter by, exports (CSV, Excel, PDF) and Copy as JSON.

![The value list of the Group column](docs/images/table-values.png)

**The host page** has the system, maintenance flags (end-of-life OS, reboot, pending
updates), usage, disks, network, sensors, graphics cards, the Docker containers by stack — with each stack's
compose menu, or **Open stack** for a Portainer stack — and the ports in use with the
container behind each one.

![Docker stacks and ports on a host page](docs/images/host-docker.png)

**Docker / Podman** collects the containers of every host by stack; **Docker Swarm** and
**Kubernetes** show the clusters found on your hosts with their nodes, services and
problems.

![Docker Swarm: nodes, services and stacks of a manager](docs/images/swarm.png)

**Portainers.** Register a Portainer with an API token (kept in the system's password store)
and Telepad reaches it through an SSH tunnel to its host. Each stack has a page with its
containers (start, stop, restart, pause, kill, remove — the risky ones ask first) and its
compose file in Telepad's editor, with a Variables page and a review before **Update the
stack**.

![A Portainer stack's page: containers and their actions](docs/images/stack-containers.png)

![The stack's compose file in the editor](docs/images/stack-editor.png)

**Files and the editor.** A file window per host, this computer on the left and the host on
the right, over SFTP. Files open in a VS Code-like editor with colour schemes (Dark Modern,
Light Modern, Monokai, Solarized …), a language picker and an indentation menu (tabs or
spaces, re-indent 2 ↔ 4).

![The file window of a host](docs/images/files.png)

![Editor colour schemes](docs/images/editor-schemes.png)

**Authorized keys** shows who can log in where, grouped by the `#` comments of
`authorized_keys`, and adds or revokes one key on many servers at once; **My keys** creates
and converts the key pairs on this computer.

![Authorized keys, by public key](docs/images/authorized-by-key.png)

**Security** lists what needs a look on every host — a cron line that pipes a download into a
shell, a process running from `/tmp`, a new SSH key, a web shell, an IOC — with what to do,
the evidence, and **Accept** (with a note) or **Approve**. **Hunt** searches every host for
your list of indicators of compromise.

**Host Management** compares Telepad's hosts with an OpenSSH config and copies, edits or
deletes per host or all at once, with a preview and a backup before the file is written.

![Host Management: Telepad next to an OpenSSH config](docs/images/host-management.png)

**Workspaces keep everything, and ask first.** Leaving a workspace (or closing Telepad)
lists what would be lost — unsaved editor text, database changes not posted, host or key
changes not applied — in one question; file transfers keep running in the background.

![Leaving a workspace: one question lists what would be lost](docs/images/workspace-leave.png)

Make sure `ssh web01` works in a terminal first: Telepad uses exactly the same client,
keys and options.

Everything else is in the [user manual](docs/USER_MANUAL.md).

## Documentation

Telepad's documentation is split by reader: people who **use** Telepad start with the user
manual; people who **change** it read the developer guide, then the crate pages and the
library guide; everyone who sends a change reads Contributing and Security. Each document is
described below with what it is for and what you will find in it.

### User manual

**Link:** [docs/USER_MANUAL.md](docs/USER_MANUAL.md) · **For:** everyone who uses Telepad

The complete guide to the app, screen by screen, with annotated screenshots from a demo lab.
It starts with how Telepad works (hosts in `telepad.db`, plain OpenSSH, a read-only script) and
the window layout (page sidebar, inner windows, workspaces), then covers every page: Hosts,
Overview, groups and clusters, Portainers and container management, My Computer, the host
detail page, Log info, Docker / Swarm / Kubernetes, refreshing and the Update Strategy. After
that come the jobs you do with hosts — adding, importing, exporting, Host Management against an
OpenSSH config — and the tools: the file window and its editor, Authorized keys and My keys,
the database browser, BMC sensors. It ends with updates, troubleshooting and the command line.
Read it when you want to know what a button does, what a message means, or how to do a task.

### Developer guide

**Link:** [docs/DEVELOPER_GUIDE.md](docs/DEVELOPER_GUIDE.md) · **For:** developers changing the code

The walk-through of how Telepad is built. It shows the five crates and the one rule that keeps
them manageable (all behaviour is in `telepad-app`, testable without a window, network or disk),
explains Model–View–Update with a real feature traced end to end, and then the parts that are
not plain GPUI: inner windows and workspaces, the shared table component (sort, filter row,
searchable value list, paging and continuous mode, exports), and the text editor (highlighting,
colour schemes, indentation). It also explains how Telepad authorizes against hosts, databases
and the Portainer API (SSH options, tunnels, the OS password store, the pinned certificate),
where each SQLite file is kept, and how the tests are organised. Read it first, before you
change anything.

### Crate pages

**Links:** [telepad-domain](docs/crates/telepad-domain.md) · [telepad-core](docs/crates/telepad-core.md) · [telepad-app](docs/crates/telepad-app.md) ·
[telepad-runtime](docs/crates/telepad-runtime.md) · [telepad-gui](docs/crates/telepad-gui.md) ·
[telepad-check](docs/crates/telepad-check.md) ·
**For:** developers working inside one crate

One page per workspace crate, all in the same shape: what the crate is and what it may depend
on, its rules, its modules grouped by area, how the other crates use it, how to extend it and how
it is tested.

- **telepad-domain** — hosts, reports and settings as values, the rules about them and the parsers;
  no I/O.
- **telepad-core** — the I/O library: ssh collection and the remote script, the SQLite stores, files / SFTP, the database client, the Portainer client, key formats,
  self-update and everything OS-specific. Includes the path of one host collection through all
  crates.
- **telepad-app** — the state and all behaviour (`State`, `Msg`, `Effect`, `update()`), the
  per-feature models and their tests; no GUI, no I/O, no outside libraries.
- **telepad-runtime** — runs the effects (database, ssh, files, dialogs) on threads, for any window;
  no GUI toolkit.
- **telepad-gui** — the `telepad` executable: the GPUI window, the pages, the table component, the editor and themes.
- **telepad-check** — the headless `telepad-check` command: every command, its exit codes and how
  to add one.

Read the page of the crate you are about to change; it tells you where code belongs.

### Outside libraries

**Link:** [docs/DEPENDENCIES.md](docs/DEPENDENCIES.md) · **For:** developers and reviewers

Every library Telepad depends on directly — gpui-kit, rfd, arboard, rusqlite,
serde, regex, ureq, rustls, keyring, the MySQL and PostgreSQL drivers, the CSV / Excel / PDF
export crates, the key-format and cryptography crates, sysinfo, windows-sys, winresource —
each answered the same way: **what** it is, **who** (which crate) uses it, **where** (which
modules), **when** it runs, **why** Telepad uses it instead of something else, and **how**
(features turned on or off, the API we call, the rules around it). An overview table lists them
all on one screen. Read it before adding, upgrading or removing a library.

### Contributing

**Link:** [CONTRIBUTING.md](CONTRIBUTING.md) · **For:** anyone sending a bug report or a change

How to report a bug (what to include, what to remove first), how to make a change (branch, the
rules from AGENTS.md that matter most, test data, the checks that must pass, conventional
commits), how to build Telepad from source on Windows, macOS and Linux, and how maintainers
make a release.

### Security

**Link:** [SECURITY.md](SECURITY.md) · **For:** users, reviewers and security researchers

How to report a vulnerability privately, and Telepad's security model: why the collection is
read-only, which in-app changes exist and what guards them, how SSH host keys are trusted, where
passwords and tokens are kept (never in Telepad's own files), and how self-update verifies what it
downloads.

### AGENTS.md

**Link:** [AGENTS.md](AGENTS.md) · **For:** contributors and coding agents

The project map: every module of every crate with its role in one line, the data flow, the
conventions (read-only rule and its exceptions, platform code, schema changes, tests, docs), where
each setting and file is kept, the validate commands, the release steps and the tracked issues.
Use it as the reference to look things up; the developer guide is the one to read top to bottom.

### Change history

**Link:** [CHANGE_HISTORY.md](CHANGE_HISTORY.md) · **For:** users and maintainers

Every release and every merged change, newest first, from the first public release (0.4.0)
onward: what changed, which issue it closed and how it was tested. Read it to see what a new
version brings or when a behaviour was introduced.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option. Unless you explicitly state otherwise,
any contribution you submit for inclusion in this work, as defined in the Apache-2.0
license, is dual licensed as above, without any additional terms or conditions.

Bundled assets: [Phosphor icons](crates/telepad-gui/assets/fonts/LICENSE-Phosphor.txt) (MIT) and
[Simple Icons](crates/telepad-gui/assets/os/ATTRIBUTION.md) OS logos (CC0).
