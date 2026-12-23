# Security

## Reporting a vulnerability

Please **do not open a public issue** for security problems. Use GitHub's private
[**Report a vulnerability**](https://github.com/yohannaftali/telepad/security/advisories/new)
form instead, with the Telepad version, your OS and steps to reproduce. You will get an
answer in the advisory thread; fixes are released as a new version, which running apps
offer through the in-app updater.

Only the latest release is supported.

## Security model

- Monitoring only runs read-only commands on hosts; `sudo` is only used as
  `sudo -n` (never prompts) for the BMC readings. Changes happen only through actions
  the user starts and confirms: Docker / BMC actions and Log info's Register / Unregister
  Systemd Journal (`sudo usermod -aG` / `gpasswd -d` for the login user, sudo asks for the
  password) in a terminal, and **Authorized keys**
  (reads `~/.ssh/authorized_keys` to list the keys — read-only; adds or removes one line in the login user's `~/.ssh/authorized_keys` after the user
  types `add` / `revoke`; it refuses to revoke the key Telepad itself logs in with).
- **Security page** (#235-#240): the security read runs `secread.sh` read-only, inline as the
  login user, or as root through the **security read helper** (#236). The helper,
  `/usr/local/libexec/telepad-secread` (root:root 0755), is installed and removed only from a
  terminal the user opened, after the helper's SHA-256 and the exact commands were shown and
  Enter was pressed; sudo asks for the password. Its sudoers rule (`/etc/sudoers.d/telepad-secread`,
  0440, checked with `visudo -cf`) allows it with **no arguments** only
  (`NOPASSWD: /usr/local/libexec/telepad-secread ""`) and turns off its logging; Telepad never
  asks for broad rules (`cat`, `find`, editors…), which would hand out root. The helper reads
  its mode from its first stdin line (one of a fixed list) and, for application rules, Hunt and
  logs, data lines that are compared with `grep -F` / `find -name` / `test` and never run. It
  never prints `/etc/shadow`, private keys or process environments; sudo rules are read as
  `NOPASSWD` lines only; passwords in crontab, audit and log lines are masked before they are
  shown or stored. Telepad reports a helper or sudoers file that was changed (Fail). Accept
  marks, approvals and Hunts are written to `history.db` (kind `security`).
- **Log info** reads SSH logins with plain `journalctl` (no sudo) only when its page opens or on
  Refresh. The `systemd-journal` group it can add lets the login user read every system log
  (not only SSH), which may hold sensitive text; it gives no write access and no root.
- **Open database…** reaches a database only through `ssh -N -L` over the host's normal
  login (`BatchMode=yes`); no database port is opened and nothing on the host is changed.
  **Import…** (#139) adds rows only after the user saw the mapping, the first rows and the
  exact `INSERT` statements and clicked Import, in one transaction, never on Read-only
  connections; a SQL file is limited to `INSERT INTO` the chosen table. Exports write only
  to the file the user picked.
  The one exception is **My Computer**: its own databases are opened on `127.0.0.1` directly
  (no SSH); any other address is refused.
- **My Computer** reads this computer read-only and without administrator rights (system
  information, `netstat -ano`, `reg query`, `docker` / `podman` on Windows; the host script
  run locally with `sh -s` on Linux / macOS, `sudo -n` only as on hosts).
  Data and structure change only after the user saw the exact SQL and clicked Run
  (`DROP` / `TRUNCATE` also need the table name typed); values are bound parameters and
  names are quoted. **Read-only** makes the server refuse writes for that connection.
  Database passwords are kept in memory, or — when the user ticks **Save password** — in
  the OS password store (Windows Credential Manager, macOS Keychain, Linux Secret
  Service); never in `telepad.db` or another file. Only the database user name is read
  from a container's environment, filtered on the host.
- **Uninstall…** on My Computer (#332, this computer only) starts a program's own uninstaller after
  the user saw the exact command. The command is read from the registry at the click, taken apart into
  a program with a full path (or `msiexec`, `rundll32`, `winget uninstall` of Windows) and its
  arguments, and started through the Windows shell, never through a command prompt; Windows asks for
  administrator rights, Telepad never has them. Anything else is refused.
- **Windows features** on My Computer (#333, this computer only) are turned on or off by one command,
  `dism.exe` from the system folder with `/Online /Enable-Feature … /All /NoRestart` or
  `/Disable-Feature … /NoRestart`, shown first and run as administrator only after Windows' own
  question. The name comes from the list just read and may only hold letters, digits, `-`, `_`, `.`.
- **Open files…** copies files only when the user clicks Upload / Download, presses F5 or
  drags files, over the host's normal SSH login (SFTP subsystem; `scp -O` or rsync over the
  same login as fallbacks; never `sudo`). An existing file is replaced only after the user
  chose Overwrite (or Newer only); copies go to a `.telepad-part` file that is renamed when
  complete. Uploads never copy Windows' file modes, so files are not made world-writable;
  rsync runs a dry run first and never deletes. New / rename / delete / permissions run
  only from the file window's dialogs (delete after a confirmation that lists the items),
  with the login user's rights (no `sudo`); names are checked to be one path element,
  renames never replace a file, and recursive delete / permission changes never follow links.
  The editor saves a file only on Save (Ctrl+S, or Save in the unsaved-changes question),
  via `<name>.telepad-part` and a rename, keeping the file's mode; it refuses to write over
  a file that changed since it was loaded unless the user clicks Overwrite.
- **Portainers** (#171) are reached only through `ssh -N -L` to the host that runs Portainer
  (`127.0.0.1:<port>` there; no direct network call). The API access token is kept only in the
  OS password store (service "Telepad Portainer"), never in `telepad.db`, the JSON export or a
  log, and is sent only as `X-API-Key` through the tunnel. Portainer's HTTPS certificate is
  trusted on first use and its SHA-256 fingerprint pinned in `telepad.db`; a different
  certificate is refused until the user accepts it. Reads use `GET` only, on open / Refresh.
  Changes (#173, owner decision) go through the Portainer API with the user's own token (so
  Portainer's permissions and activity log apply), only from a button the user clicked:
  stack start / stop / delete (confirmed; delete needs the name typed), the stack editor's
  Update (after a review of the diff and the changed variable names; refused when the stack
  changed meanwhile unless Overwrite), and container start / stop / kill / restart / pause /
  resume / remove (kill and remove confirmed). Only the documented endpoints are called
  (`/api/stacks/{id}/start|stop`, `DELETE /api/stacks/{id}`, `PUT /api/stacks/{id}`, and
  Docker's container routes under `/api/endpoints/{id}/docker`). Stack variable values are read
  only into the editor, shown hidden by default, and never logged; `history.db` records what
  was done and the result.
- New host keys are accepted on first connect (`StrictHostKeyChecking=accept-new`);
  a **changed** host key is rejected, as with plain ssh.
- Host fields are validated before they are saved, because the database is rendered
  into an ssh config; values are passed to ssh as separate arguments, never through a shell.
- **Updates** are downloaded only from this repository's GitHub release downloads. Each release has a
  list of its files' SHA-256 (`SHA256SUMS`) signed by the maintainer (`SHA256SUMS.minisig`, #316). The
  updater checks that signature against the two public keys built into Telepad and the download against
  the list before anything is replaced; without a valid signature it installs nothing and says why. The
  private keys are kept by the maintainer with a passphrase, never in the repository or on GitHub, so
  somebody who can change the release page cannot make an update that Telepad installs. The signature
  covers what GitHub built: the maintainer signs the finished files and does not build them again.
  Versions before the first signed release check only the SHA-256.
- To check a download by hand, with [minisign](https://jedisct1.github.io/minisign/) and
  `release.pub` from `crates/telepad-domain/src/keys/`:
  `minisign -V -p release.pub -m SHA256SUMS`, then `sha256sum --ignore-missing -c SHA256SUMS`.
- Telepad stores no SSH passwords or keys: it uses the OpenSSH client and the key files
  your ssh config already names (database passwords: see above). `telepad.db` holds host names, addresses, users and
  key *paths*, so treat it like an ssh config and do not share it.
