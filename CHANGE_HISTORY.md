# Change History

Newest first.

## [2026-12-24] — release 0.12.1
- Since 0.12.0: file dialogs no longer close Telepad on Windows (#337)
- #337 tested and merged with PR #338; CI on main green on Windows, macOS and Linux
- No change of a database format: 0.12.0 and 0.12.1 open the same files

## [2026-12-24] — fix(runtime): file dialogs no longer close Telepad (#337)
- On Windows Telepad ended a few seconds after a file dialog opened: the dialog ran inside `dispatch`, its message loop ran the one-second clock, which borrowed the app a second time
- All 20 dialogs go through `Runtime::pick` (new `dialog.rs`): the window opens them when nothing is borrowed, owned by the Telepad window; the choice comes back in `frame`, files are read and written on a thread. One dialog at a time. `clippy.toml` refuses the blocking `rfd::FileDialog`; the rule in `AGENTS.md` changed with it
- Direct dependency `raw-window-handle` in telepad-runtime (it was in the build already)
- Verified: 4 new runtime tests; by hand on Windows 11 with throwaway data: Export all… held open 62 s, clicked twice, cancelled, saved with and without history; Import… and Folder… held 11 s; hosts exported; Telepad closed with a dialog open. Not verified: dialogs on macOS and Linux by hand, the other dialogs one by one

## [2026-12-24] — fix(runtime): Telepad closes by itself while a file dialog is open (Config, Export all…)
- Issue #337 created on GitHub
- Scope: telepad-runtime (native file dialogs), telepad-gui (core)
- Labels: bug

## [2026-12-23] — release 0.12.0
- Since 0.11.3: Markdown and LaTeX previews (#327, #328), uninstall a program (#332), Windows features (#333), new pages open maximized (#326), windows of this computer reopen without hosts (#331)
- #326 and #331 tested and merged with PR #336
- No change of a database format: 0.11.3 and 0.12.0 open the same files

## [2026-12-23] — feat(ui): new pages open maximized (#326); fix(ui): windows of this computer reopen without hosts (#331)
- #326: `Workspace::open` starts a new window maximized; one that is open, or comes back with a workspace, keeps its size, place and state. Restore gives the page's normal size
- With it: a maximized window can be dragged by its title (it gets its normal size back under the mouse), snapped from its Maximize button it remembers that size, and closing a page leads back to the one used before, never to a minimized one
- #331: file, editor and database windows of This computer reopen with an empty inventory; windows of hosts wait. A failed read of the hosts no longer drops the saved Host window
- Files: `workspace.rs`, `update.rs` (telepad-app), `desk.rs` (telepad-gui), manual, developer guide

## [2026-12-23] — #333 tested, merged and closed
- PR #335. For real on Windows 11: Telnet Client turned on and off again; nothing else changed. Dark theme looked at too
- Not tested by hand: answering No to Windows' question, a feature that needs a restart or a download, Windows' own dialog, 100 %

## [2026-12-23] — #328 and #332 tested, merged and closed
- #328 with PR #330 (previews of files with Windows line endings fixed after CI found it), #332 with PR #334
- All CI checks and five builds passed for both; what was not tested by hand is in the comment of each issue

## [2026-12-23] — feat(local): Windows features on My Computer (#333)
- A section lists every optional feature with its state, read from WMI without administrator rights on its own thread (20 s at most); a note where one is better off (SMB 1.0, Telnet and TFTP clients, PowerShell 2.0). `telepad-check --local` prints them, `--json` has `features`.
- A box turns one feature on or off after a question with the exact `dism` command, which alone runs as administrator; then the features are read again and other changes are told. Never `/Remove`, never a restart. **Open Windows Features…** opens Windows' own dialog. Logged in `history.db` (kind `computer`).
- Verified: domain, app and window tests; read-only on a real Windows 11: 135 features, those that are on match Windows; the list and the question by hand in the light theme at 200 %. Not verified: turning a feature on or off for real, Windows' own dialog, dark theme and 100 %.

## [2026-12-23] — feat(local): uninstall a program from My Computer (#332)
- A red bin per row and **Uninstall…** in the right-click menu start the program's own uninstaller after a question with the exact command (`programs::uninstall_command`, read from the registry at the click); MSI packages always by `/x {code}`, also `rundll32` and `winget uninstall`; anything else has a grey bin with the reason.
- Started through the Windows shell (`platform::run_shown`), so Windows can ask for administrator rights; never a command prompt, never silent. The list is read again for up to 5 minutes, because many uninstallers end at once and go on as a copy. Logged in `history.db` (kind `computer`).
- Verified: domain, app and window tests; read-only on a real Windows 11: 98 of 102 programs can be removed; by hand with a throwaway test program (question, running, removed, missing file) in light and dark at 200 %. Not verified: a real program, the administrator question answered No (tested in `update()` only), 100 %.

## [2026-12-23] — feat(local): Windows features on My Computer — see them and turn them on or off
- Issue #333 created on GitHub
- Scope: telepad-domain, telepad-core (local, platform), telepad-app, telepad-gui (host)
- Labels: enhancement

## [2026-12-23] — feat(local): uninstall a program from My Computer's Installed applications
- Issue #332 created on GitHub
- Scope: telepad-domain, telepad-core (local, platform), telepad-app, telepad-gui (host)
- Labels: enhancement

## [2026-12-23] — fix(ui): windows of this computer do not reopen when the inventory has no hosts
- Issue #331 created on GitHub
- Scope: telepad-app (update)
- Labels: bug

## [2026-12-23] — #327 tested, merged (#329) and closed
- Checks and builds green on Windows, macOS and Linux; what was tried by hand is in the issue

## [2026-12-23] — feat(editor): formulas in the Markdown preview, LaTeX colours and a simplified LaTeX preview (#328)
- Formulas are drawn by `latex-rust` 3.0.3 (pure Rust, STIX Two Math built in) on background threads; mistakes stay as source with the reason; prices stay text.
- `.tex` / `.sty` / `.cls` / `.bib` have colours; `.tex` has Code, Preview and Side by side. Nothing is run, no file named in the text is opened.
- Verified: domain, core and headless window tests incl. unfinished, random and hostile text; the real window on Windows at 200 % in light and dark. Typing beside 200 formulas 10.8 ms (Code 15.7 ms, release). Not verified by hand: 100 %, macOS, Linux.
- Found by CI on Windows: a `.tex` or Markdown file with Windows line endings gave code blocks a blank first line and
  formulas a stray `\r`; the previews now read both line endings alike (`markup::unix_lines`)

## [2026-12-23] — feat(editor): Markdown files with Code, Preview and Side by side (#327)
- Three views per tab, linked scrolling, a dragged divider, Ctrl+Shift+V; the preview includes unsaved text and is made off the window's thread.
- The Markdown reader moved from `telepad-gui` to `telepad-domain` (`files/markup.rs`); the file preview uses the same blocks and draws only those on screen. Raw HTML no longer swallows the paragraph after it; tables have columns, struck-through text is struck.
- Verified: domain, app and headless window tests; the real window on Windows at 200 % in light and dark, at the smallest window size, with the wheel over each half; typing in a 1 MB file 12.9 ms side by side, 13.4 ms in Code. Not verified by hand: 100 %, dragging the divider, a file of a remote host (same code as a local one).

## [2026-12-23] — feat(editor): LaTeX — colours for .tex files, formulas in the Markdown preview and a simplified preview
- Issue #328 created on GitHub (depends on #327)
- Scope: telepad-domain (syntax), telepad-gui (editor, preview)
- Labels: enhancement

## [2026-12-23] — feat(editor): Markdown files with Code, Preview and Side by side views
- Issue #327 created on GitHub
- Scope: telepad-app (editor), telepad-gui (text_editor, preview)
- Labels: enhancement

## [2026-12-23] — feat(ui): open a new page maximized instead of at a small fixed size
- Issue #326 created on GitHub
- Scope: telepad-app (workspace), telepad-gui (desk)
- Labels: enhancement

## [2026-12-23] — release 0.11.3
- **Updates are signed** (#316): Telepad installs a release only with a valid signature. Installed versions can still update to this one.
- **A host cannot stop Telepad with its output** (#312, #315): reads stop at 64 MiB, deeply nested JSON no longer ends the program, a crash in background work shows as an error.
- **Config import** in the background and all or nothing (#313); **Cancel** stops rsync (#314); the **Replace** preview names every host it deletes (#318).
- Inside: the long functions split, typed errors for the rest (#317).
- No change to the schema of `telepad.db`, `preference.db`, `history.db`, `update.db`: 0.11.2 and 0.11.3 open the same files.

## [2026-12-23] — feat(update): signed releases (#316, pull request #325)
- Owner decision: one signer, the release key on their computer with a passphrase, a spare key offline. Public keys in `telepad-domain/src/keys/`.
- `SHA256SUMS` + `SHA256SUMS.minisig` per release; `release_sign::signed_sha256` before the download. The workflow makes a draft, `scripts/sign-release.ps1` signs and publishes.
- Verified: valid, missing, wrong, altered signature; the script against a made-up release with test keys. Not verified before the first signed release: a real update from one signed release to the next.

## [2026-12-23] — refactor: long functions split, last typed errors (#317, pull request #324)
- `update()` of `telepad-app` and `run*` of `telepad-runtime` list groups of messages; the arms moved unchanged into a file per group (longest function 280 lines, was 1,896). `SftpError::NotFound`, `DecodeError`, `ApiError`, `BmcError`.

## [2026-12-23] — chore: #302 leftovers (#318, pull request #323)
- The Replace import preview names every host it deletes, rows with an unusable name included; `HostEntry` has no `Default`; `Model::local` is a type of its own.

## [2026-12-23] — fix(collector): limit host output, report crashed workers (#315, pull request #322)
- 64 MiB per read (`ReadErrorKind::TooMuch`), 1 MiB per line of a file search; `caught` turns a panic of a worker into its error; dates and sums out of range no longer panic. `tests/damaged.rs`: 6,000 damaged fixtures through all parsers.

## [2026-12-23] — fix(files): Cancel stops rsync (#314, pull request #321)
- The process tree of a dry run or copy is stopped within a second. Verified live in CI (`files-live`) and on Windows; not tried by hand in the window.

## [2026-12-23] — fix(config): import off the UI thread, in one transaction (#313, pull request #320)

## [2026-12-23] — fix(security): serde_json, calamine, url updated; cargo audit in CI (#312, pull request #319)
- The older JSON reader could overflow the stack on a long nested answer (about 1.7 MB) from a host or a Portainer and end the program.

## [2026-12-23] — issues from the architecture audit of 0.11.2
- #312 fix(security): update serde_json and calamine, run cargo audit in CI (bug)
- #313 fix(config): import settings and history off the UI thread, in one transaction (bug)
- #314 fix(files): Cancel stops a running rsync (bug)
- #315 fix(collector): limit host output, report crashed workers, safe number parsing (bug)
- #316 feat(update): signed releases (enhancement)
- #317 refactor(app): split the long update functions, typed errors for the rest (enhancement)
- #318 chore: #302 leftovers and outdated review notes (enhancement)
- Proposed for 0.11.3: the first four.

## [2026-12-22] — release 0.11.2
- **A down host says why** in the Hosts table, also in a narrow window (#303); **Mac hosts** show processor, macOS version, uptime, load and memory (#306); file lists keep their height in a small window (#297); the password store never stops the window (#299).
- Inside: typed errors (#300), runtime by area and colours by role (#301), `telepad-domain` (#302).
- No change to the schema of `telepad.db`, `preference.db`, `history.db`, `update.db`: 0.11.1 and 0.11.2 open the same files.

## [2026-12-22] — #302 tested and merged
- Pull request #311; CI green on Windows, Ubuntu, macOS, db-live, files-live. `boundary.rs` first failed on CI's Windows (CRLF checkout), fixed.

## [2026-12-22] — refactor(arch): telepad-domain, Alias, own types for `telepad-check --json` (#302)
- New crate `telepad-domain`: values, rules and parsers, without I/O, clock, JSON or TOML. `telepad-core` keeps the I/O and passes the types on under the same module names; items and tests moved as they were. `telepad-app` depends on `telepad-domain` only; `telepad-domain/tests/boundary.rs` keeps it so.
- `Alias`: a host's name, made only from safe text. `HostEntry` holds one; the dialogs keep plain text (`HostText`) until it is saved. An import with a bad name is refused with the same message as before.
- `telepad-check --json` prints its own types; the output is unchanged, field order included (fixture written by the old types).
- `update()` reads no files and parses no JSON: IOC import / export, pasted hosts, the Config page's JSON and the job results of `update.db` are read by the runtime.
- Small differences: a `telepad.db` row whose name is no alias (written by another program) is left out and named in the status bar, before it reached the ssh config; a bad name in the Config page's JSON is reported with its line; a `Host` block with such a name is read-only in Host Management; "already exists" for a new key comes from the worker; an unreadable `sec_jobs` row is dropped.
- `HostName` and `User` stay text checked by `HostEntry::validate`: both may be empty or any name ssh resolves, so a type of their own would check nothing more.

## [2026-12-22] — #301 tested and merged
- Pull request #310; CI green on Windows, Ubuntu, macOS, db-live, files-live.

## [2026-12-22] — refactor(gui): runtime by area, colours by role, one virtual list (#301)
- `telepad-runtime`: `lib.rs` (4 773 lines) keeps `Runtime`, `frame`, `dispatch` and the routing; everything else moved unchanged into one module per area.
- `theme::Palette` by role (`danger`, `warning`, `success`, `info`, `link`, `accent`, `special`, `highlight`, `muted`, `usage_*`, …); its values are `Ink`s that only `theme.rs` can make. No colour value outside `theme.rs` / `schemes.rs` (fan, logos, titles, tabs, comparison lines included). `P::danger` / `warning` / `color` take roles.
- `ui::lines` (Docker / Podman page and host cards), `ui::Framed::framed` (the repeated rounded border), `clock::short` (one age formatter; a pause of two days or more now reads "2d 0h").
- `Secret` in `telepad-core/src/secret.rs`, wiped on drop; the database password field is one.
- Reviews: architects diff OK with notes (`run_files` is still one long function, moved as it was), gpui-ux audit OK.
- Verified: all tests, clippy, fmt; the moved runtime code compared line by line; old and new window side by side on the demo lab, dark and light. Not seen in the real window: the Docker page with containers, the comparison view.

## [2026-12-22] — #303 tested and merged
- Pull request #309; CI green on Windows, Ubuntu, macOS, db-live, files-live.

## [2026-12-22] — fix(ui): a down host says why in a narrow Hosts table (#303)
- `collector::ReadError` = `ReadErrorKind` (unreachable, timed out, key refused, host key changed, no shell, read failed) + the whole text; the kind is set where the error is made. `HostState::error` carries it.
- Hosts table: warning icon + short label in the OS column (at least `OS_LEAST` wide), then the last known OS; whole message in the tooltip. Also for a host that went down after it was read (it showed only its OS before). The filter box finds label and message.
- Exit code 126 with "Permission denied" is a shell that may not run, no longer "authentication failed".
- Reviews: architects diff OK, gpui-ux diff OK; both gaps above were found there and fixed.
- Verified: demo lab at 900 px in dark and light at 200 % and dark at 100 %; headless window test; unit tests.

## [2026-12-22] — #306 tested and merged
- Pull request #308; CI green, the macOS job read a virtual M1. Not verified: a physical Mac with two kinds of cores, an Intel Mac, a Mac over SSH.

## [2026-12-22] — fix(collector): read the processor and system facts of a Mac (#306)
- `script.sh` prints `===MACOS===` on Darwin only, in the daily part (`sw_vers`, processor, cores by kind) and in the live part (boot time, load, `vm_stat`, swap, `top`); `telepad-core/src/macos.rs` parses it; `HostReport::cpu_core_kinds` (kept in `update.db`) and `cpu_text`. Memory as Activity Monitor counts it.
- Host page: "Apple M2 Pro (12 cores: 8 performance + 4 efficiency)", other hosts "<model> (4 cores)"; a value not reported is a dash with the reason in its tooltip. `telepad-check` prints the same text.
- CI's macOS job reads the Apple Silicon runner and checks the values.
- Reviews: architects diff OK with notes (`top -l 2` makes a Mac's read a second or two longer), gpui-ux diff OK.
- Verified: script output old / new identical in Debian and BusyBox containers (live numbers masked); fixtures Apple Silicon, Intel (documented formats) and a real virtual M1 (CI); 779 tests, clippy, fmt. Not verified: a physical Mac with two kinds of cores, an Intel Mac.

## [2026-12-22] — #300 tested and merged
- Pull request #307; every criterion passed (tester found two more text checks in the runtime, fixed with `SftpError` / `Sftp::alive`); CI green on Windows, Ubuntu, macOS, db-live, files-live.

## [2026-12-22] — refactor(core): typed errors instead of matching error text (#300)
- `telepad-core/src/files/error.rs`: `FileError` (`Cancelled`, `NeedPassword`, `WrongPassword`, `Other`; `after(cancel, text)` decides "cancelled" by the flag). `transfer::plan`, `transfer::Event::Done`, `between::run` events and `archive::extract` return it; app `FmMsg::Planned` / `Finished` / `ArchiveDone` carry it and match variants (`NEED_PASSWORD` / `WRONG_PASSWORD` constants gone).
- `db::JobError` (`NoFile`, `Cancelled`, `Other`) for `DbMsg::Exported` / `Dumped` (`dump::run` decides "cancelled" by its stop flag) instead of the texts "cancelled-dialog" / "cancelled".
- `db::compress::OpenError` gains `NoMatch`, `TooBig`, `ZipBomb` (same messages, path prefix kept); its tests match variants.
- `files::sftp::SftpError` (`NoServer`, `Other`) from `Sftp::connect`: the file window falls back to `scp` by the variant; the preview drops a session when `Sftp::alive()` says its ssh ended, instead of matching "Connection" / "SFTP:" (found by tester).
- AGENTS.md Conventions: an error the code branches on is a typed variant.
- Reviews: architects diff OK with notes (a redundant inner "Cancelled" text mapped by the flag in RunBetween; no own test for `JobError::after`).
- Verified: 773 tests (new `FileError` test, app tests on variants), clippy, fmt. Live tests (`files-live`, `db-live`) run in CI.

## [2026-12-22] — fix(collector): macOS hosts show the processor as "?" — read Apple M-series / Intel CPU, cores, OS, uptime, load, memory
- Issue #306 created on GitHub
- Scope: telepad-core (script.sh, parse.rs, model.rs), telepad-gui (host.rs)
- Labels: bug

## [2026-12-22] — #297 tested and merged
- Pull request #305; every criterion passed (headless test at three sizes, real window before / after); CI green on Windows, Ubuntu, macOS.

## [2026-12-22] — fix(files): a small window keeps the file lists, nothing overlaps the panel (#297)
- `files.rs`: the lists keep `LIST_MIN` (180 px: filter row, header, about four entries); the panel below shrinks first (`panel_height`: at most `PANEL_SHARE` 45 % of the window, never below `PANEL_MIN` 90 px); the middle row grows but never shrinks below its panes; if the window is still too small, the file window scrolls (scrollbar) instead of laying the status rows over the panel's tabs. Manual (Files) explains it.
- Reviews: architects diff OK with notes (preview pane `h_full` in a content-sized row: Likely fine, not seen in a run), gpui-ux diff OK with notes (list inside a scrolling page; toolbar wraps to 3 rows in narrow panes — a menu would save height).
- Verified: headless test at 900x550, 1100x620, 1900x800 (lists >= LIST_MIN, above the panel tab) and `panel_height` checks; real window 1800x1100 at 200 % before / after (0.11.0: toolbars, status row and tabs overlap; now separated, the window scrolls). 771 tests, clippy, fmt.

## [2026-12-22] — #299 tested and merged
- Pull request #304; every criterion passed (slow fake store test, app states, real window shows the background answer); CI green on Windows, Ubuntu, macOS.

## [2026-12-22] — fix(runtime): password-store calls off the UI thread (#299)
- `telepad-runtime/src/vault.rs`: `Vault` trait (database passwords, Portainer tokens, Remote Desktop passwords), `OsVault` the real store, `move_token`; the runtime holds `Arc<dyn Vault>` and calls it only from worker threads. Remote Desktop check / save / forget and the Portainer token save / move / forget moved off the UI thread (database passwords and Portainer reads already were).
- App: `Editor::rdp_cred_busy`, `PtForm::saving` (a second click sends nothing); window: "saving…" and disabled buttons. Manual, developer guide, runtime crate page, AGENTS.md data flow.
- Reviews: architects diff OK with notes (`mod vault` made private; no window test for the busy labels), gpui-ux diff OK with notes (Test kept in place while saving).
- Verified: runtime test with a slow fake store (5 effects return at once, every call on another thread, 5 answers arrive); app tests for both states; 770 tests, clippy, fmt. Not verified: a real locked keyring on Linux.

## [2026-12-22] — fix(ui): Hosts table cuts a down host's error to a few letters in a narrow window
- Issue #303 created on GitHub
- Scope: telepad-gui (hosts.rs), telepad-app, telepad-core collector
- Labels: bug

## [2026-12-22] — gpui-ux: DPI awareness, responsive windows and tables
- `.claude/skills/gpui-ux/SKILL.md`: new standards 2 (DPI: logical pixels, rem-based text measuring, crisp icons, per-monitor awareness, checks at 100 / 150 / 200 %) and 3 (responsive: layout by measured width, minimum window sizes, dialogs that fit and scroll, tables with content widths that shrink / scroll / turn compact, wrapping toolbars, pane minimums); High severity for scale or size failures. `references/telepad.md`: how Telepad does it (`desk::fit`, `fill_widths`, `pager::NARROW`, cards per line) and the known gaps (#297, Hosts OS column).
- Planner's UI criteria, coder's Build step and tester's window checklist name DPI and responsive layout.

## [2026-12-22] — gpui-ux: semantic colours only, hex values only in the theme
- `.claude/skills/gpui-ux/SKILL.md`: hex values live only in the theme / palette / scheme files; the app names colours by role (success, warning, danger, info, accent, muted, surface, border, text…), never by hue or value; a hue-named palette is a finding; new roles get light and dark values. Audit severity for colour findings.
- `references/telepad.md`: `Palette` hue names mapped to roles until #301 renames them.

## [2026-12-22] — tester and reviewer use the architects and gpui-ux skills
- Reviewer Step 4 runs `architects` (diff of the merge) and, for window changes, `gpui-ux` (diff audit); the old egui module list is replaced by the crate boundaries of AGENTS.md; Step 8 maps their severities to REOPEN / COMMENT / PASS WITH NOTES / NEW ISSUE.
- Tester Step 4 gets a review gate (both results present, run in diff mode if missing; no Confirmed Critical / High left in scope) and Step 6 the gpui-ux window checklist (4 states, keyboard only, light and dark, narrow window, names, risky actions); its module list now names the crates.

## [2026-12-22] — gpui-ux skill added; planner and coder comply with it
- `.claude/skills/gpui-ux/SKILL.md` (owner's UI/UX skill): gpui 0.3 names, project tokens instead of invented ones, spacing scale with named fixed sizes, light and dark, risk and confirmation, accessibility and wording, cheap `render()` (#296), Build / diff audit / full audit modes. Telepad details in `references/telepad.md` (theme roles, `Palette`, components to use, states, keymap styles, owner decisions, manual and tests).
- Planner adds a UI/UX section with acceptance criteria to issues that change a window; coder builds with the skill and runs its diff audit before the tester hand-off (personal and repo copies).

## [2026-12-22] — architects skill: diff mode, evidence, performance and tests pillars
- `.claude/skills/architects/SKILL.md`: diff mode (short table, coder uses it) and full audit; every finding verified and marked Confirmed / Likely, counts without test code; commands per pillar; severity and score scales; pillars 7 GPUI performance and 8 tests; effort / risk per refactor; open issues reported as "known: #N"; code against the locked versions; a "checked, nothing found" section; proposed issues for planner.
- Telepad details moved to `.claude/skills/architects/references/telepad.md` (layers, decisions that are not findings, patterns, tests, commands). Coder calls the skill with `args: "diff"`.

## [2026-12-22] — architecture review: #299-#302 filed, architects skill added
- Whole-codebase review (clean architecture, DTOs, GPUI, Rust style, DRY, security), score 7/10. Issues #299 (password store off the UI thread, bug), #300 (typed errors), #301 (runtime split, virtual-list helper, palette, Secret zeroized), #302 (telepad-domain crate, value types, check JSON DTOs) on GitHub.
- `.claude/skills/architects/SKILL.md` (owner's review skill) added: gpui 0.3 names, a Telepad section mapping its layers to the crates and the documented decisions, read-only git / cargo tools allowed.

## [2026-12-22] — release 0.11.1
- **A faster window** (#296): only what changed is drawn again. An idle window with many hosts uses a few percent of one processor core instead of 15 % or more, typing answers at once, the Docker / Podman page and the Hosts cards build only what is on screen, and spinners and fans no longer redraw the window.
- No change to `telepad.db`, `preference.db`, `history.db`, `update.db`: 0.11.0 and 0.11.1 open the same files.

## [2026-12-22] — #296 tested and merged
- Pull request #298; every criterion passed (idle 2.5 % of one core, a key press 4-6 ms, Linux software drawing in CI); CI green on Windows, Ubuntu, macOS.

## [2026-12-22] — fix(gui): a key press draws one page; Hosts cards build only what shows (#296)
- After a change the focused window is built in the same frame, the others once changes pause (50 ms, at most 250 ms), together; `Fm` / `Ed` / `Browser` no longer draw themselves on every model change (their page does). Hosts cards are a `list` of card lines. `TELEPAD_PERF=2` prints every frame.
- Files: crates/telepad-gui/src/{desk,hosts,files,text_editor,database,perf,tests_perf}.rs, AGENTS.md, docs/DEVELOPER_GUIDE.md, docs/crates/telepad-gui.md
- Verified (Windows, copy of a 57-host inventory, five windows): typing in the Docker filter 4-6 ms per key frame (Docker page only), the other windows after a pause 14-17 ms; idle 2.5 % of one core; 770 tests, clippy, fmt.

## [2026-12-22] — #296 tested, not yet resolved
- Passed: idle 2-3 % of one core (installed 0.11.0: 16 %, same data), 2-3 % while collecting, My Computer with fans 5.8 %; covered / unchanged pages not rebuilt (test); Docker page builds only what shows; pages draw correctly on Windows.
- Not yet: card pages (Hosts cards, Groups, Clusters) still build every card; a frame after a model change 15-21 ms (target 16 ms). Linux software drawing not run (CI runs on a pull request only).

## [2026-12-22] — fix(gui): the window builds only what changed (#296)
- Pages are cached views (`desk::PageView`): built again on a model change, their own state, or each second only if they show the time (`clock.rs`). Spinner and fans turn in the painted scene (`turn.rs`), the runtime's tick draws nothing when it changed nothing, background results at most 10 frames a second. The Docker / Podman page is a `list` that builds only the stacks on screen. `TELEPAD_PERF=1` frame and page times.
- Files: crates/telepad-gui/src/{core,desk,docker,shell,turn,clock,perf,tests_perf,files_panel,host,hosts,strategy,main}.rs, crates/telepad-runtime/src/lib.rs, AGENTS.md, docs/DEVELOPER_GUIDE.md, docs/crates/telepad-gui.md
- Verified: headless (60 hosts, 600 containers, 7 windows, release): spinner step 243 -> 1.2 ms, model change 443 -> 32 ms, Docker page 367 -> 6 ms; real window on Windows with a copy of a 57-host inventory and 5 windows: 2-3 % of one core idle (installed 0.11.0: 16 %), a frame after a model change 15-21 ms. 769 tests, clippy, fmt.
- Not verified: macOS, Linux software drawing (CI), typing measured directly.

## [2026-12-22] — fix(files): in a small window the file lists get no height and the status row overlaps the panel tabs
- Issue #297 created on GitHub (found while testing #296; also in 0.11.0)
- Scope: telepad-gui
- Labels: bug

## [2026-12-22] — fix(gui): window lags — every change and every spinner step redraws all open windows and rows
- Issue #296 created on GitHub
- Scope: telepad-gui
- Labels: bug

## [2026-12-22] — 0.11.0 released, #286 and #273 closed
- All eight packages verified against their SHA-256; a 0.10.0 copy on Windows updated itself to 0.11.0 and opened the same data.
- Not tried by hand: macOS, Windows 10, Remote Desktop, the installer.

## [2026-12-22] — #275, #278-#285 tested and merged
- Pull requests #290-#295; the packaged programs start and draw on Windows, macOS and Linux (x86_64, aarch64) in CI.

## [2026-12-22] — release 0.11.0
- **New window**: Telepad is drawn with GPUI instead of egui (#273). Same pages, data and settings, a modern look, text of the system's own font, an editor with undo per step, right-click menu, and SQL queries in the same editor. An idle window costs almost nothing.
- Linux without a graphics driver works (X11 / XWayland with software OpenGL). Linux needs fontconfig and libxkbcommon-x11.
- No change to `telepad.db`, `preference.db`, `history.db`, `update.db`: 0.10.0 and 0.11.0 open the same files.

## [2026-12-22] — feat(gui): Telepad's window is GPUI, egui is gone (#286)
- `crates/telepad-gpui` became `crates/telepad-gui` (binary `telepad`); one workspace and one `Cargo.lock` again; eframe / egui_extras removed. App icon and version info, `--open-ssh`, fonts of PDF exports (Ubuntu, Hack), the screen for a database of a newer Telepad (#180).
- Found while taking new pictures of every page of the real window and fixed: submenus showed an empty box instead of their icon (menu icons are now pictures made from the icon font); the "Close Telepad?" question lay behind an open dialog; dates in monospace were cut; tables with short columns did not fill the width; the snap layouts were covered by a tooltip.
- Black window on Ubuntu 22.04 without a graphics driver (Mesa's software Vulkan): Telepad starts again with OpenGL when there is no hardware Vulkan. Only when OpenGL is there. A window that cannot open says why and ends the program. CI had passed it, as the title bar has colours; it looks inside the window now.
- Work-in-progress signs and fans turn in steps on a timer (`turn.rs`): on a computer without a graphics card they took more than a processor core, now about 15 %.
- Manual, README, developer guide, crate pages and library list rewritten for the GPUI window; all screenshots new (demo lab with Docker, Swarm and Portainer).
- Every text of the old window's code compared with the new one: no function is missing.
- CI starts the window on Windows, macOS and Linux (`scripts/try-window.sh`), also from the release packages.

## [2026-12-21] — feat(gui): GPUI database windows (#285)
- Login, tree, Host / Database / Table / Data / Query tabs, grid with filters, pages, editing and Post, structure editor, export, import, whole-database dumps, Run SQL file, SQL log. Queries have the text editor (colours, find, undo).
- With this every page of the window exists in GPUI. #287-#289 merged (#278, #279, part of #280); macOS key names fixed in the tests that stopped #290.

## [2026-12-21] — feat(gui): GPUI Files window (#284)
- Both panes with tabs, details and icons view, groups, thumbnails, keys, drag and drop (between panes, onto folders, with the right button, from the file manager), transfers, history, shelf, search, disk use, preview, Quick Look, archives and every dialog.
- Checked: behaviour tests on the real view; upload, preview, icons, delete question and editor on a demo host (Windows).

## [2026-12-21] — feat(gui): GPUI text editor (#283)
- Tabs, six shortcut styles, eleven colour schemes, find / replace / go to line, indentation, languages, line endings, encodings, Open / Save as / Insert, changed-on-disk question with diff, side by side compare with scrolling by line. Also for a stack's compose file and the configuration's JSON; Editor colours in the settings menu, both editor rows in Config ▸ Settings.
- Checked: behaviour tests on the real view, a key file of a demo host in the real window (Windows).

## [2026-12-21] — feat(gui): GPUI Portainer pages (#281)
- Portainers, Portainer - [name], Stack page with containers, compose file and review, Variables; every confirmation as before (Delete needs the stack's name). Highlighting of the compose file comes with #283.

## [2026-12-21] — feat(gui): GPUI pages Tools (#282)
- Authorized keys (by server, by public key, Add / revoke, My keys, All accounts), Host Management, Log info with security events, Update Strategy, Config.
- Left for #283 (editor): editor colours and keys in Config ▸ Settings, highlighting in the JSON tab.

## [2026-12-21] — feat(gui): GPUI pages Monitor (#280); Docker, Kubernetes, Swarm (#281)
- Host page and My Computer, Groups, Clusters, Hosts - [name], Security, Certificates; host editor with Remote Desktop settings, import, paste, How it runs.
- Docker / Podman, Kubernetes and Docker Swarm pages. Portainers follow.
- Buttons by risk take their colours from the theme (gpui-kit draws custom button colours at 20 %).

## [2026-12-21] — feat(gui): GPUI table component (#279)
- `table.rs`, built on GPUI's own list: sort, filter row with value list, fitted and dragged widths, pager and continuous mode, row drag, right-click menu with Filter by, exports and Copy as JSON. `menu.rs`: menus with submenus.
- Hosts page on it, with cards, Group / Cluster columns and reordering.

## [2026-12-21] — feat(gui): GPUI inner windows, workspaces and pickers (#278)
- `desk.rs`: inner windows with tabs: move, resize, minimize, maximize, cascade, snap layouts (edges, picker at the top, under the maximize button); same layouts in `preference.db` as the egui window.
- Workspace and window pickers, Arrange, settings menu, software update, add / delete / leave a workspace, the question before closing.
- `ui.rs`: pages stay plain functions of the model; text fields are bound to the drafts.

## [2026-12-21] — feat(gui): trial window with GPUI (#275); go for the migration
- `crates/telepad-gpui` (own workspace, not released): shell, light / dark theme and the Hosts page on the real runtime; `--speed` scrolls 100 000 rows. Core: `platform::x11_when_wayland_has_no_vulkan`.
- CI `gpui.yml`: tests, builds and starts the window on the five release targets; a blank picture fails.
- Results and recommendation in `docs/studies/gpui.md`. Owner decision on #273: go, release as 0.11.0 when the whole window has moved. Steps: #278-#286.
- Verified: headless tests, Windows (demo hosts), Ubuntu 22.04 / 24.04 without a graphics driver on X11 and Wayland, macOS and Windows machines of CI. Not tried: Windows 10, Remote Desktop.

## [2026-12-21] — Tested and merged: #274 the runtime in its own crate
- Merged in #276; CI green on Windows, macOS and Linux (incl. files-live with the runtime's live tests, db-live and all five release builds).
- `files-live` failed first: the runner had no Wayland headers, which `rfd` needs to build; it installs them now.

## [2026-12-21] — refactor(runtime): the runtime in its own crate, without egui (#274)
- `crates/telepad-gui/src/runtime.rs` is now `crates/telepad-runtime/src/lib.rs`; the window behind it is `trait Window` (repaint, focused, copy_text, close, pdf_fonts), for egui in `telepad-gui/src/window.rs`. `rfd` and `arboard` moved along. Nothing changes for the user.
- CI: `files-live` now also runs the runtime's live tests (undo, move, preview, thumbnails, transfer queue); until now they ran only by hand.
- Owner decisions on #273: look, components and speed all count; new window features and releases wait for the whole migration; Linux without a graphics driver is a must.
- Verified: fmt, clippy, all workspace tests, live tests against the lab, the real window on Windows.

## [2026-12-21] — Study: GPUI as the user interface
- `docs/studies/gpui.md`: a prototype ran `telepad-app` unchanged behind a gpui-kit window; measurements, gaps, risks, order.
- Issues #273 (overview), #274 (runtime without egui), #275 (trial window and go / stop gate) created on GitHub. The later steps get their issues after a go.
- Scope: telepad-gui. Label: enhancement.

## [2026-12-21] — Telepad 0.10.0
- The Files window becomes a file explorer (#248):
  - Navigation: back / forward, clickable path bar, favorites, visited folders (#249); the panes work from the keyboard, with a status row (#250); tabs and a shelf (#251).
  - Cut, copy, paste, move, duplicate, drops from the file manager (#254); undo / redo and the Recycle Bin (#255); batch rename with preview (#257).
  - Preview pane and Quick Look (#252); search in subfolders by name, type, size, date and content (#253); archives opened, extracted and made (#258); folder sizes, disk use and checksums (#259).
  - Transfers: pause, Retry that goes on, queue, small files over several connections, Verify, Keep both, a notification at the end (#256).
  - Details or icons with thumbnails, groups and columns, remembered per folder; 100 000 files scroll smoothly (#260).
- Dialogs open centred (#246).

## [2026-12-21] — Tested and merged: #256 transfer queue, #260 folder views; #248 done
- Merged in #271 and #272; CI green on Windows, macOS and Linux (incl. files-live and all release builds).
- The overview #248 is closed: #249-#260 are all in.

## [2026-12-21] — feat(files): view per folder, groups, icons with thumbnails (#260)
- Core `files/view.rs`: `Look` and `Views` (kept in `Places`: nearest folder above, reset, 200 folders per computer), `FileType`, groups by type / date / size, thumbnails (160 px, checked like previews).
- App: the look follows the listing, sort included; thumbnails asked for what is on screen (host: only when switched on, 4 MiB each), at most 800 per window. Runtime: one worker per window with its own SFTP connection.
- GUI `views/file_view.rs`: the list of a pane is prepared once and kept until something changes (before, every frame copied, sorted and formatted every row), icons view, folding groups, View menu, an icon per kind of file.
- Measured (release build, headless): 100 000 files, first frame 0.11 s, then 1 ms a frame while scrolling in details (1.6 ms worst) and 0.7 ms in icons.
- Verified: fmt, clippy, workspace tests (inheritance, limit, kinds, groups, thumbnail rules, keys, wheel, mouse, folding, hidden columns); live over SFTP (a picture and a broken one); real window on Windows (icons, thumbnails, folding, View menu).
- Not verified: macOS / Linux GUI.

## [2026-12-21] — feat(files): transfer queue — pause, retry, parallel, verify, keep both (#256)
- Core: `transfer::run_many` (pause between chunks, small files over several SFTP connections, parts continued with `put_at` / `get_from`, failed files keep their part), `Decision::KeepBoth`, `checksum::verify` / `verify_text` / `remote_many`, `between` verifies before a move deletes the original. `platform::notify`. New: `notify-rust`.
- App: large copies of a window queue (Sooner / Later), Pause / Pause all, Retry (earlier answers hold, copied files left, files Verify found wrong copied again, what moved left out), the overwrite question as one list with a choice per file and for all (Skip until chosen), one question at a time.
- GUI: queue buttons, total progress and time left, the list question, Verify and Small files at once in Transfer settings. Runtime: at most 5 extra SFTP logins per window for all its copies.
- Fixed on the way: a second transfer's question or start dropped the question that was open, which left the first transfer waiting for ever.
- Measured in the lab, 200 files of 2 kB, one / four connections: 0.71 s / 0.27 s on the same PC, 62.3 s / 16.2 s with 20 ms of delay each way.
- Verified: fmt, clippy, workspace tests (queue order, questions, pause and speed, retry rules, moves, notification, everything drawn headless, a move with a corrupted copy keeps the original); live against the lab: parts continued in both directions, Keep both, one and four connections give the same files, a changed copy named; through the runtime: pause in the middle of 120 MB, Verify of text and binary, Retry after a folder that could not be written.
- Real window (Windows, a lab host with 40 ms round trip): two 143 MiB copies queue, the question list with Keep both, total and time left, Pause all / Resume all. It showed that a waiting copy had no Cancel; added.
- Not verified: macOS / Linux GUI.

## [2026-12-21] — Tested and merged: #258 archives
- Merged in #270; CI green on Windows, macOS and Linux (incl. files-live).

## [2026-12-21] — feat(files): archives — open, extract and compress zip and tar.gz (#258)
- Core `files/archive.rs`: format by content, index, `entries_at`, `plan` (absolute / `..` / drive paths, links, devices and names this side cannot store refused; 1000:1 per entry, 64 GiB in all, tar.gz ratio), `extract` into any `Remote` through `.telepad-part` with an entry capped at its declared size, `password_ok` (ZipCrypto / AES), `compress` zip / tar.gz from any `Remote` (links left out). New: `tar`; `zip` gains `aes-crypto`.
- App `archive.rs`: a pane shows an archive read-only (`Pane::archive`), Enter / Up / F5 / drag inside it, Extract here / to the other pane / to…, the existing-files question (Overwrite / Skip / Newer only), the password (per extraction, never kept), Compress…; `Pane::busy` loading screen with Cancel.
- Runtime: a host's archive copied here over SFTP first (per-window temp folder, removed on close / exit), plan with existing files, extraction and compression on a thread.
- Verified: fmt, clippy, workspace tests (round trips zip / tar / tar.gz, detection by content, unsafe paths, links, devices, Windows names, bombs by ratio / total / overlong entry, AES password, existing files by decision, dates; update() rules for open / navigate / read-only / extract / password / compress / no SFTP; everything drawn headless); live against the lab: packed from the host over SFTP, extracted back twice (overwrite), byte-identical, link left out, no `.telepad-part` left.
- Not verified: the real window; the native folder picker of Extract to….
## [2026-12-21] — Tested and merged: #259 sizes, disk use, checksums
- Merged in #269; CI green on Windows, macOS and Linux (incl. files-live and all release builds).

## [2026-12-21] — feat(files): folder sizes, disk use and checksums (#259)
- Core: `files/shell.rs` (the read-only `sh` runner shared with search), `files/usage.rs` (tree largest first, 50 files kept per folder, unreadable folders counted; this computer walked, a host by `find -xdev` + `stat`, over SFTP when its `stat` is not GNU / BusyBox), `files/checksum.rs` (SHA-256 + MD5; `sha256sum` / `md5sum` on a host, else read over SFTP). New: `md-5`.
- App: `Pane::sizes` (Calculate size, until the next listing), `UsageView` (Disk use tab: Scan, into / up, show in the pane), Properties checksums with an expected value; nothing is counted without a click.
- GUI: right-click Calculate size / Disk use of this folder, Disk use tab with bars, Checksums part of Properties.
- Verified: fmt, clippy, workspace tests (tree sums and order, the rest row, host lines and denied paths, local scan, known digests, expected box, update() rules, all drawn headless); live against the BusyBox lab (shell and SFTP scans agree, locked folder counted, `sha256sum` and SFTP read-back agree, a `$(id)` path stays data).
- Not verified: the real window; macOS hosts (the SFTP route is covered by the lab test).

## [2026-12-21] — Tested and merged: #253 search
- Merged in #268; CI green on Windows, macOS and Linux (incl. files-live).

## [2026-12-21] — feat(files): search in subfolders (#253)
- Core `files/search.rs`: `Query::parse` (words, `*` / `?`, `type:`, `ext:`, `size:`, `dm:`, `file:` / `folder:`, `content:"…"`; mistakes explained), `local` walk (links and other file systems not entered, binary and > 8 MiB files counted), `script` / `remote` for a host: one fixed read-only `sh` (search text and folder in quoted here-documents, `find -xdev`, `/proc` and `/sys` pruned, `nice`, `timeout`), results streamed, Cancel kills ssh, 2000 results / 2 minutes.
- App: `SearchView` per window, the latest search wins; Show in its folder (selected once listed), editor, copy to the other pane, shelf. This computer searches after a pause in the typing; a host only on Search / Enter (owner decision).
- GUI: Ctrl+Shift+F, Search tab in the bottom panel (box, Cancel, counts, results table with Line column); editor and copy disabled on a host without SFTP.
- Verified: fmt, clippy, workspace tests (query, matching, local walk, script carries values as data, host lines, update() rules, the tab drawn headless with typing / Enter); live against the BusyBox lab (names, filters, content, binary / big, locked folder, link not followed, cancel, missing folder); the script under GNU tools (Debian).
- Not verified: the real window; macOS / Linux GUI.

## [2026-12-21] — Tested and merged: #252 preview pane and Quick Look
- Merged in #267; CI green on Windows, macOS and Linux (incl. files-live and all release builds).

## [2026-12-21] — feat(files): preview pane and Quick Look (#252)
- Core `files/preview.rs`: kinds by name, read limits (text 256 KiB, pictures / archives 32 MiB, Load anyway up to the editor's limit / 256 MiB), `build`: text with charset and highlighting language, Markdown, pictures (dimensions checked before decoding, scaled to 2048 px), SVG with no outside resources, zip / tar / tar.gz lists, folders. `platform::open_file` (never programs or scripts) / `reveal`. New: `image`, `resvg` (core), `pulldown-cmark` (gui).
- App: `Preview` per window, the latest asked for wins; `FileDraft::preview_due` delay for the pane. Runtime: a preview worker per window with its own SFTP connection; a read stops at its limit or when another preview is asked for, and the connection goes on.
- GUI: Preview pane (top bar), Quick Look (Space, arrows, Esc), `views/preview.rs` incl. a Markdown renderer that opens nothing.
- Fixed while testing: a file that is not a tar (shorter than one block) was listed as an empty tar.
- Verified: fmt, clippy, all workspace tests (new ones for kinds, pictures refused by size, SVG loading nothing, archives, charset, the app rules, Space / arrows / Esc, every kind drawn headless); live over SFTP through the runtime (part of a long log, the next read on the same connection, Load anyway, Markdown).
- Not verified: the real window (the PC was in use); macOS / Linux GUI.

## [2026-12-21] — Tested and merged: #251 tabs and shelf
- Merged in #266; CI green on Windows, macOS and Linux.

## [2026-12-21] — feat(files): tabs in each pane and a shelf (#251)
- App: `PaneTab` per pane (the shown tab is the pane; hidden ones keep their `Pane` and `TabView`: path, filter, selection, cursor); listings answered in the order asked go to their tab; new / show / close / pin / move; tabs saved in the layout as `SavedTab` tokens after the two folders (older layouts open as before). Shelf: `Model::file_shelf`, add / remove / clear, Copy all through the #254 copy (one per computer, the usual overwrite question, gone items reported).
- GUI: tab bar (shared `widgets::tab_bar`), Ctrl+T / Ctrl+W / Ctrl+Enter / Ctrl+Shift+A, middle click, menu items, Shelf tab in the bottom panel. Fixed while testing: the pane's status row could be pushed under the bottom panel (#250); the list and the status row now have fixed areas.
- Verified: fmt, clippy, all workspace tests (new ones for tab state, routing of listings, pin / move / close, saved layout round trip, shelf); Windows 11 real window with throwaway data: Ctrl+Enter and Ctrl+T tabs, shelf add and Copy all, tabs back after a restart.
- Not verified: macOS / Linux GUI; the shelf with items on a host (the same copy as #254, tested live there).

## [2026-12-21] — Tested and merged: #257 batch rename
- Merged in #265; CI green on Windows, macOS and Linux.

## [2026-12-21] — feat(files): batch rename with preview (#257)
- Core `files/batch.rs`: rules (find / replace with regex, case, before / after, date, number, extension), preview with every conflict, `rename_all` in the order names become free; rings go through one temporary name and are taken back as a whole when a step fails. Undo as one step (`Change::RenamedMany`).
- F2 or Rename with several items opens the dialog; every changed name is in the history entry.
- Verified: fmt, clippy, all workspace tests (new ones for rules, conflicts, chains, rings, failing steps; the dialog with real clicks in a headless window); a swap and its undo over SFTP, and through the real runtime, on a lab host.
- On Windows 11 in the real window (lab host): files copied in Explorer pasted with Ctrl+V, cut, duplicate, batch rename, undo / redo, Recycle Bin and back. Found and fixed there: letters typed after another key still belonged to the name before it (type-to-jump, #250).
- Not verified: drag and drop from the real Explorer (simulated events only); macOS / Linux GUI.

## [2026-12-21] — Tested and merged: #255 undo and Recycle Bin
- Merged in #264; CI green on Windows, macOS and Linux.

## [2026-12-21] — feat(files): undo / redo and the Recycle Bin (#255)
- Operations report `undo::Change`s (rename, new folder / file, permissions with each item's old mode, moves by rename, recycled items); `undo::apply` looks at each item first and refuses when it is no longer as left. App: undo / redo list per window, history entries, all panes of that computer listed again.
- Deletes on this computer go to the Recycle Bin (`files/trash.rs`, crate `trash` 5.4.2); refused items are asked about with the reason; Shift+Del deletes for good.
- The `trash` crate is unmaintained since its last release; it is used in one file only (docs/DEPENDENCIES.md).
- Verified: fmt, clippy, all workspace tests; the real Recycle Bin on Windows 11 and the Trash on Linux (`TELEPAD_TEST_TRASH=1`: put, restore, name taken meanwhile, link); undo / redo end to end on a lab host (`live_file_windows_undo`).
- Not verified: an item the Recycle Bin refuses on a real network drive (behaviour tests only); macOS; by hand in a window.

## [2026-12-21] — Tested and merged: #254 cut, copy, paste, move
- Merged in #263 (a1e192e); CI green on Windows, macOS and Linux.

## [2026-12-21] — feat(files): cut, copy, paste, move and duplicate, drop from the file manager (#254)
- Core `files/between.rs`: plan and run a copy or move between any two computers (this one, hosts over SFTP): rename inside one file system (`statvfs` id, drive or device), else copy to `.telepad-part`, size check, then delete the original; replaced files are set aside until the new one is in place. `ops::move_into_new`.
- App: shared clipboard (`Clip`), paste of files from the file manager, Duplicate, Move over, drops with a Copy / Move menu, folder moves on a host confirmed, both folders listed again in every open window, history of both hosts.
- GUI: menu, toolbar Paste, keys, drop targets on folder rows, files dropped from outside.
- Owner decision: moves on a host only over SFTP, no command there (AGENTS.md).
- Verified: fmt, clippy, all workspace tests; new ones for the engine, the app rules, and real drag / key / drop events in a headless window; live against three lab hosts (host to host, on one host, across its file systems, to this computer), also end to end through the real runtime (`live_file_windows_copy_and_move`).
- Not verified: by hand in a window (the PC was locked), so not Ctrl+V and drops from the real Explorer; macOS / Linux GUI.

## [2026-12-21] — Tested and merged: #249 navigation and favorites
- Merged in #262 (113c7e5); CI green on Windows, macOS and Linux.

## [2026-12-21] — feat(files): back / forward, clickable path bar, visited folders and favorites (#249)
- Per pane: Back / Forward (buttons, Alt+Left / Right, mouse side buttons), a path bar of clickable parts that turns into a text box (click beside them, Ctrl+L), the last 15 folders, favorites (add, rename, reorder, remove; one that cannot be opened offers its removal). The filter box moved to the pane's title row.
- Kept in `settings` `files_places:<alias>` (no schema change, so in the Config export as it is). They follow a renamed host, as `files_paths` / `files_opts` now do too, and go with a deleted one. An open file window follows the rename of its host.
- Files: core `files/places.rs`, `store.rs`; app `files.rs`, `state.rs`, `update.rs`; GUI `views/files.rs`, `runtime.rs`, `icons.rs`; manual.
- Verified: fmt, clippy, all workspace tests (new ones for history, path parts, favorites, rename / delete, and real mouse / key events on the path bar); Windows 11 window against a lab host over SFTP: path parts, Back / Forward, visited list, add / reorder / missing favorite, after a restart, config export.
- Not verified: macOS / Linux GUI; mouse side buttons only through injected events; the manual's screenshots still show the old row.

## [2026-12-21] — Tested and merged: #250 keyboard control and status row
- Merged in #261 (7a0cdfb). `sysinfo` became a dependency on every platform (`disk` feature) after CI failed on Linux / macOS.

## [2026-12-21] — feat(files): keyboard control of the file panes and a status row (#250)
- File panes: cursor with arrows / Page / Home / End (Shift extends, Ctrl only moves), Ctrl+Space, Ctrl+A, Invert selection, Enter, Backspace / Alt+Up (the folder left is selected), Tab between the panes, type-to-jump, Ctrl+F, Esc, Ctrl+Shift+N, Ctrl+Shift+C, Alt+Enter, F6 / Ctrl+R; the F-keys as before. Active pane coloured, cursor row framed and scrolled into view.
- Status row per pane: items, selection with size, free space (SFTP `statvfs@openssh.com`, `sysinfo` on this computer; empty without SFTP).
- Files: `files/{mod,sftp}.rs`, app `files.rs`, GUI `views/files.rs`, `table.rs` (`Spec::scroll_to`), `runtime.rs`; manual, developer guide.
- Verified: fmt, clippy, all workspace tests incl. new ones fed with real key events; live tests against the sshd lab image (free space equals `df`); on Windows 11 the real window driven with real keys, this computer and the lab host over SFTP.
- Not verified: macOS / Linux GUI; free space on a host without SFTP is not shown (by design).

## [2026-12-21] — feat(files): bring file explorer features inspired by Arke to the Files window (overview)
- Issue #248 (overview) and #249-#260 created on GitHub, from a study of Arke 0.14.1's documentation
- Arke is AGPL-3.0: ideas only, no code or assets
- Owner decisions: #253 search on a host only after Search / Enter, on this computer while typing; #254 move / copy directly on this computer, on a host only over SFTP; #258 archives on a host read through this computer, with a loading screen while working
- Scope: files (file window)
- Labels: enhancement

## [2026-12-21] — Tested and merged: #246 centred dialogs
- Merged in #247; CI green on Windows, macOS and Linux.

## [2026-12-21] — fix(ui): dialogs open in the middle of the app window (#246)
- Seven dialogs were a bare `egui::Window` without a position: Software update, host editor, Import hosts, Import from pasted text, the Host Management form, How it runs, the database cell value. New `widgets::dialog_window` opens them centred each time, movable while open; a dialog of fixed size keeps its centre when its content grows.
- Files: `widgets.rs`, `views/{update_window,editor,import,host_sync,run_info,database}.rs`, developer guide, crate page, AGENTS.md.
- Verified: fmt, clippy `-D warnings`, `cargo test --workspace` (core 350, app 256, gui 27; new test: centred on open, stays where dragged, centred on reopen in a smaller window, grows around its centre), release build. Windows 11 GUI through UI Automation with throwaway data: the first five open 0 px off centre, Software update also after the window was resized.
- Not verified: How it runs and the cell value in the real window (same helper); macOS / Linux GUI; the live database tests were not switched on (no database code changed).

## [2026-12-21] — fix(ui): dialogs open off-centre — Software update, host editor, import, How it runs, cell value
- Issue #246 created on GitHub
- Scope: ui (`telepad-gui` views, `widgets.rs`)
- Labels: bug

## [2026-12-21] — Telepad 0.9.21
- Database windows, SQL dumps (#244): Export database… writes a whole MySQL / MariaDB or PostgreSQL database to `.sql`, `.sql.gz` or `.sql.zip` (tables, rows, views, routines, triggers, events, sequences); Run SQL file… restores such a file after a preview and the database name typed, never on Read-only; table Export / Export result can be compressed and Import reads `.gz` / `.zip`. Merged in #245.
- Query tab (#243): MySQL / MariaDB scripts with `DELIMITER` run; Run current statement sends a whole `BEGIN … END` block. Merged in #245.

## [2026-12-18] — Tested and merged: #243 DELIMITER, #244 SQL dumps
- Merged in #245 (72a0449); both issues closed by the PR.
- Tested on Windows 11 with throwaway MariaDB 11.8 / PostgreSQL 16 containers and throwaway Telepad data files: live dump / restore round trips on both engines; GUI driven through UI Automation (Export database, Run SQL file, typed-name and Read-only gates, zip chooser, compressed table export / import); owner's manual check of the Query tab (#243).
- Fixed while testing: Run current statement split a routine block again (9cc1ef7); the confirm box's placeholder looked typed.
- CI green on Windows, macOS, Linux (checks, db-live, files-live, five release builds).
- Not verified: PostgreSQL through the GUI; macOS / Linux GUI.

## [2026-12-18] — fix(db): Run current statement sends a routine block whole (#243)
- Found by the owner's GUI check of #243: Run current statement inside `CREATE PROCEDURE … END` sent only the head (ERROR 1064): `statement_at` found the whole block, but the window then ran it through `QueryRun`, which split it again without its `DELIMITER` context.
- New `DbMsg::QueryRunOne` (one statement, not split; same Read-only and danger checks, shared `query_run`); the Query tab's Run current statement uses it. Behaviour test in `tests_db.rs`.

## [2026-12-18] — feat(db): SQL dumps as .sql / .sql.gz / .sql.zip (#244)
- Issue #244 addressed on GitHub (branch `244-sql-dumps`, built on #243's `DELIMITER` splitter).
- Core: `db/compress.rs` (gzip / zip `Sink` through `.telepad-part`; `read` by content with 4 GiB / 1 GiB / 2 GiB caps and a 1000:1 zip-bomb ratio; zip entries in memory only), `io.rs` (CSV / SQL exports compressed, import of `.gz` / `.zip`, `ExportDone` with sizes), `dump.rs` (Export database: MySQL `SHOW CREATE …` with `DELIMITER ;;` routines, triggers' own database name dropped from their head, bodies naming the database reported; PostgreSQL DDL from the catalog incl. sequences, identity / generated columns, constraints, indexes, views, functions, triggers; full values, binary as hex; read-only), `restore.rs` (Run SQL file: plan with kinds / dangers / database switches / client commands and `COPY … FROM stdin` data never sent; run with stop or go on, PostgreSQL one transaction with savepoints, Cancel between statements), `client.rs` (`text_rows`, `stream_rows`, `exec`, `enter`), `sql.rs` (resumable `Splitter`, MySQL `/*!…*/` kept as statements). `flate2` became a direct dependency.
- App: `db_dump.rs` (forms, typed database name, Read-only refused, one file job at a time, zip entry chooser, SQL log entries); GUI: toolbar and tree menu items, Export database / Run SQL file / zip dialogs, compression in Export and Export result; runtime worker `stop` flag.
- Verified: fmt, clippy `-D warnings`, `cargo test --workspace` (core 350, app 256, gui 26) incl. live round trips on MariaDB 11.8 and PostgreSQL 16 containers (`TELEPAD_TEST_MYSQL` / `TELEPAD_TEST_PG`: every object kind, binary, Unicode, generated / identity columns, stop / go on / cancel, one transaction). GUI driven through UI Automation on Windows 11 with throwaway data files against the MariaDB container: Export database → `.sql.gz`, Run SQL file into an empty database (16/16, identical rows and objects), typed name gate, Read-only gate, zip chooser, table export to `.sql.gz` and import back. Fixed while testing: the confirm box's placeholder looked like typed text.
- Not verified: PostgreSQL through the GUI (My Computer did not list the test container; core live tests cover it), macOS / Linux GUI.

## [2026-12-18] — feat(db): SQL dumps as .sql / .sql.gz / .sql.zip — compressed table export / import, whole-database dump and Run SQL file restore
- Issue #244 created on GitHub
- Scope: db (database browser: `db/io.rs`, new `db/dump.rs`, database window)
- Labels: enhancement
- Owner decisions: both parts (compression for the #139 per-table export / import, and whole-database dump + restore); MySQL / MariaDB and PostgreSQL. Run SQL file widens the #52-#54 / #139 exception: any statement, only after a preview and the database name typed, never on Read-only.

## [2026-12-18] — fix(db): DELIMITER in MySQL / MariaDB routine dumps (#243)
- Issue #243 addressed on GitHub. `db/sql.rs` `split_statements`: on MySQL / MariaDB a `DELIMITER <token>` line (first word of a statement, any case) changes the terminator until the next one; its line is never sent; the token is cut from the statement. Strings, identifiers, comments and text inside a statement are not commands; PostgreSQL unchanged. Run, Run current statement, Read-only / danger checks, SQL log and SQL import (#139) all use the splitter.
- Files: `crates/telepad-core/src/db/sql.rs`, `db/io.rs` (test), `db/client.rs` (live test), `crates/telepad-app/src/tests_db.rs`, `docs/USER_MANUAL.md`, `docs/crates/telepad-core.md`, `AGENTS.md`.
- Verified: fmt, clippy `-D warnings`, `cargo test --workspace` (core 333, app 252, gui 26); live test against a throwaway MariaDB 11 container (`TELEPAD_TEST_MYSQL`): the dump creates the procedure, two `CALL`s update the row. Not verified yet: GUI (tester).

## [2026-12-18] — fix(db): Query tab fails on DELIMITER in MySQL / MariaDB routine dumps (ERROR 1064)
- Issue #243 created on GitHub
- Scope: db (database browser: `db/sql.rs` splitter, Query tab)
- Labels: bug

## [2026-12-14] — Telepad 0.9.20
- Certificates page (#233, #234): TLS certificates served (ports with SNI / STARTTLS, container ports) and kept in files (Let's Encrypt, acme.sh, mail suites, Nginx Proxy Manager), kind, expiry, wrong names, broken chains, ports that disagree, renewed but not deployed; `cert` flag on the Hosts table; `telepad-check --certs`. Merged in #242.
- `secread.sh` version 2: a helper installed by 0.9.19 shows as outdated until set up again.

## [2026-12-14] — Tested and merged: #233, #234 certificates
- Tested on Windows 11 (release build) against one development host, on a copy of the database with that host only; read-only.
- Headless: `telepad-check --certs --json` → 2 container ports (self-signed, expiry 2120-08-18), SHA-256 and expiry identical to a direct `openssl s_client` on the host; Nginx Proxy Manager found (its only proxy host is plain HTTP, so nothing served on 443); `/etc/letsencrypt/live` reported not readable for the login user.
- GUI: sidebar Certificates (window restored with the workspace, key `certs`); host page section with Read now; extra ports / names form (port 99999 refused, `2445` + a test name saved and read again: both container ports probed with the name); right-click Watch → Warn row, amber `cert 1` flag with hover detail on the Hosts table, page lists it without Show all; Stop watching clears the flag; Mark expected → `OK · expected`; thresholds (Fail 40 > Warn 30 refused, 7 saved); last read restored from update.db after a restart; 900 px window and light theme usable.
- Fixed while testing: the empty-table note sat below the paged table (now above it); Subject / SANs empty for certificates without CN or SANs (now the subject); marks shown next to the status.
- Not verified: a host with Let's Encrypt / commercial certificates, STARTTLS mail ports and the root helper (none on the test host); macOS / Linux GUI.

## [2026-12-14] — feat(certs): Certificates page — TLS certificates served and kept per host (#233, #234)
- #233: `secread.sh certs` (read-only, with the slow tier as `Job::Certs`, 240 s, as root through the #236 helper when it is set up): `openssl s_client` to `127.0.0.1` on listening TLS ports (443, 8443, 9443, 465, 993, 995, 636, 7071; STARTTLS 25 / 587 / 143 / 110), ports containers publish for 443 / 8443 / 9443 (each port probed once), extra ports; SNI names from `hostname -f`, nginx `server_name` (any position on the line), Nginx Proxy Manager proxy hosts, mail-suite `domaincerts`, extra names (cap 150 probes, 8 in parallel, one 0x1f line per certificate); core `certs.rs` (kind, `covers` with wildcards, `evaluate`); Certificates page (sidebar → Monitor, `Win::Certificates`, layout key `certs`) with the table component, thresholds (21 / 30 / 7 days), right-click Mark expected / Watch / Open host; host page Certificates section with Read now and extra ports / names / files; `FlagKind::Certificate` (`cert Nd`); `telepad-check --certs`; schema 8 `cert_hosts`.
- #234: certificate files (Let's Encrypt live, acme.sh, `/root/le_deploy`, mail-suite commercial / per-domain, Nginx Proxy Manager `live/npm-*` and `custom_ssl/npm-*`, extra paths; never a key; unreadable listed), NPM proxy hosts per certificate (used by / not used), renewed but not deployed, files not served, a served file flagged on its port only.
- `secread.sh` is `TPV=2`; the 0.9.19 helper's SHA-256 is in `helper::KNOWN_OLD` (shows as outdated, not changed).
- Verified: fmt, clippy `-D warnings`, `cargo test --workspace` (core 329, app 251, gui 26); the certs mode in an Alpine lab (nginx with a self-signed certificate, two names, a newer certificate on disk) and parsing under bash 3.2; `telepad-check --certs` on one development host (two container certificates, NPM detected, its only proxy host plain HTTP — checked with a direct read-only `openssl s_client`; `/etc/letsencrypt` reported as not readable for the login user). Not verified yet: GUI (tester), a host with Let's Encrypt / commercial certificates and the helper.

## [2026-12-14] — Telepad 0.9.19
- #235 **Security** page (sidebar → Monitor): findings of every host with Accept (with a note) and Approve; sensitive services on all interfaces, mail queue, host audit results (`/var/lib/telepad/audit/*.result`, Lynis) and stale audits; red `security` flag on the Hosts table and cards; host page Security section; `telepad-check --security`
- #236 Optional read-only **security read helper** with one argument-less sudoers rule, set up / removed from a terminal that shows its SHA-256 and the exact commands
- #237 Approved state per host: new startup entries (crontabs of all users, systemd, rc.local, profile.d, autostart, login scripts…), new SSH keys of every account (Authorized keys → **All accounts**), disguised / deleted / temp-folder processes, reverse-shell-like connections, unexpected outbound mail, new destinations, risky passwordless sudo rules, world-writable programs root runs, firewall drift, daily package integrity check
- #238 Central **IOC** list (CSV / text / STIX 2.1 import and export, in the Config export) matched every round, and **Hunt** across hosts; `telepad-check --hunt`
- #239 Log info → **Security events**: password spraying, success after failures, login bursts, injection payloads in mail, unknown script pages answering (web shells), fail2ban counts
- #240 Application profiles: web shell patterns and new scripts in web roots, dumps in public folders, known-unsafe settings (shipped rules + your own `security_rules.toml`, also in templates and running copies), stale pid files, cron outside managed blocks, PHP / Node.js end of support
- #223 Table filter boxes padded in their own blue row; pointing hand on links and buttons
- Database `telepad.db` schema 7 and `update.db` version 2 (older Telepad versions still open them)

## [2026-12-14] — Tested and merged: #235, #236, #237, #238, #239, #240
- PR #241 (branch `235-security`): fmt, clippy `-D warnings`, `cargo test --workspace` (core 323, app 248, gui 26), release build; CI on Windows, Ubuntu, macOS, db-live, files-live
- Headless, read-only, on one development host chosen by the owner: `telepad-check --security` (exposed PostgreSQL ports match `ss -tln`; exit 3 on Fail) and `--hunt` (test process IOC: 3 hits, test file name: none); false positive found and fixed: `/bin/sh` running dash flagged as disguised
- GUI on Windows 11, driven by desktop input with screenshots, on a copy of the database holding that host only: Security page, Accept / Remove, Approve all (587 items), Hosts tab menu, Set up security read access… (terminal on the host, matching SHA-256 and exact commands, Ctrl+C installed nothing — checked on the host), IOCs (validation, Add, Import with a skipped line, Export STIX), Hunt and Cancel, Settings validation / Defaults, host page section and profile switches, Hosts table `security` flag, Log info → Security events, Authorized keys → All accounts, persistence across a restart, light and dark theme, 900 px window. Fixed during the test: Info / Needs read access text colour, hunt evidence in the detail, Detail column width, stale IOC error after an import
- Not verified: macOS / Linux GUI on screen (CI only); the helper's install step on a real host (cancelled by design)

## [2026-12-14] — feat(security): Security page, read helper, baseline, IOCs and Hunt, log events, application profiles (#235-#240)
- #235: Sidebar → Monitor → **Security** (`Win::Security`, layout key `security`): Findings (host filter, Show accepted / OK, details with evidence, Accept with a note / Remove, Approve, Approve all), Hosts, IOCs, Hunt and Settings tabs; host page Security section and button; red `security N` flag (`HostState::security_flag`) on the Hosts table and cards for unaccepted Fails and stale audits. Checks: sensitive services on all interfaces (listeners and published container ports, editable list), mail queue (Postfix / Exim, thresholds and growth), host audit results (`/var/lib/telepad/audit/*.result`, Lynis) with staleness. Model `Check` / `Finding` / `Severity`, accept marks in `telepad.db` (schema 7) keyed by host + check + key. `telepad-check --security`.
- #236: one read-only `secread.sh` for every security read, run inline as the login user or as root through `/usr/local/libexec/telepad-secread` with one sudoers rule that allows no arguments (`… NOPASSWD: <helper> ""`, logging off for it). **Set up / Remove security read access…** in a user-opened terminal: shows the helper's SHA-256 and the commands, `visudo -cf` first, runs after Enter, sudo asks for the password; the script travels gzip + base64 (Windows command line limit; cmd.exe refuses an over-long command with a message). Changed / outdated helper, owner / mode and extra sudo lines are findings. Owner decision recorded in `AGENTS.md` Conventions.
- #237: approved baseline per host in `update.db` (version 2, `sec_baseline`): startup entries (crontabs of all users, cron dirs, systemd system / user units, rc.local, init.d, xinetd, profile.d, ld.so.preload, autostart, login scripts, at), SSH keys of every account, outbound destinations (program + port); "Approve all" on first read, new / changed → Fail with Approve; temp / hidden / download-to-shell lines; processes (deleted / memfd, temp or hidden folder, disguised as a kernel thread or system program, busy CPU over rounds); connections (interpreter-owned, SMTP from non-mail hosts, new destination); hardening (noexec mounts, risky NOPASSWD rules with Cmnd_Alias, world-writable programs root runs, firewall runtime vs saved); daily package integrity job (`rpm -Va` / `debsums` / `dpkg --verify`, 360 s). Authorized keys → **All accounts** tab (read-only).
- #238: IOC list in `telepad.db` (`iocs`, in the Config export / import and preview), validated per kind, import CSV / text / STIX 2.1, export CSV / text / STIX; matched every round against connections, processes, startup entries, containers and hashes; **Hunt** on all / group / cluster / chosen hosts (data lines only, capped, cancellable, history entry); `telepad-check --hunt`.
- #239: Log info → **Security events** (1 / 7 / 30 days, Events / By account / By address): SSH, mail (Postfix, Dovecot, suite audit logs), web access logs, fail2ban; rules spray / brute force, success after failures, burst, injection payloads in mail (with IOC candidates), unknown script pages answering 2xx (page baseline, Approve all pages); thresholds on Security → Settings.
- #240: application profiles detected in the slow read (mail, web servers, PHP, Node.js, Java web, proxies, supervisord; per-host switches); daily application scan (240 s): web shell patterns and script baseline in web roots, dumps / archives / `.env` in public folders, advisory rules (`security/advisories.toml` + local `security_rules.toml`, file / template / running copy), stale pid files, cron entries outside a managed block; PHP / Node.js end of support (`eol::app_end_of_support`). New dependency: `toml`.
- Files: `crates/telepad-core/src/{secread.sh, security/*, seclog.rs, collector.rs, script.sh, parse.rs, model.rs, store.rs, strategy.rs, history.rs, eol.rs, config_bundle.rs, platform.rs}`, `tests/fixtures/security/*`, `crates/telepad-app/src/{security.rs, tests_security.rs, logins.rs, update.rs, state.rs, msg.rs, workspace.rs}`, `crates/telepad-gui/src/{runtime.rs, views/security.rs, views/logins.rs, views/keys.rs, views/detail.rs, views/workspace.rs, ...}`, `crates/telepad-check/src/main.rs`, docs.
- Verified: fmt, clippy `-D warnings`, `cargo test --workspace` (core 322, app 248, gui 26); the script in Alpine (BusyBox) and Debian containers as root and as a normal user with planted cron lines, processes, keys, web shell, dump, unsafe setting and stale pid; the helper installed with the exact sudoers rule in a demo-lab container (`visudo -cf` OK, `sudo -n` without arguments works, any argument refused, SHA-256 / owner / mode reported); `telepad-check --security` and `--hunt` against two demo-lab hosts over SSH. Not verified: the interactive setup terminal end to end (needs a TTY), the GUI on screen (built and tested headless), macOS / Linux GUI.

## [2026-12-14] — feat(security): application check profiles — web shells, secrets in public folders, advisory rules on file and running copy, app end of support
- Issue #240 created on GitHub
- Scope: telepad-core (profiles/, eol.rs), telepad-app, telepad-gui; depends on #235, #236
- Labels: enhancement

## [2026-12-14] — feat(logs): security events — SSH / mail / web log rules for password spraying, success after failures, web shell requests and injection payloads
- Issue #239 created on GitHub
- Scope: telepad-core (seclog.rs), telepad-app (logins.rs Events tab), telepad-gui (views/logins.rs); depends on #235, #236
- Labels: enhancement

## [2026-12-14] — feat(security): central IOC list, continuous matching and a read-only Hunt across all hosts
- Issue #238 created on GitHub
- Scope: telepad-core (ioc.rs, store.rs), telepad-app, telepad-gui (views/ioc.rs), telepad-check `--hunt`; depends on #235-#237
- Labels: enhancement

## [2026-12-14] — feat(security): startup entries, all accounts' SSH keys, suspicious processes, outbound connections and hardening against an approved baseline
- Issue #237 created on GitHub
- Scope: telepad-core (helper sections, security.rs rules, baseline in update.db), telepad-app, telepad-gui; depends on #235, #236
- Labels: enhancement

## [2026-12-14] — feat(security): read-only security helper with one argument-less sudoers rule, installed from a user-opened terminal
- Issue #236 created on GitHub
- Scope: telepad-core (secread helper + setup script), collector; needs an owner decision (user-opened terminal exception); depends on #235
- Labels: enhancement

## [2026-12-14] — feat(security): Security page — exposed sensitive services, mail queue, host audit results and stale audits
- Issue #235 created on GitHub
- Scope: telepad-core (script.sh `===MAILQ===` / `===AUDIT===`, security.rs), telepad-app (`Win::Security`), telepad-gui (views/security.rs), telepad-check `--security`
- Labels: enhancement

## [2026-12-14] — feat(certs): certificate files on disk (Zimbra, acme.sh, certbot, Nginx Proxy Manager) and a renewed-but-not-deployed flag
- Issue #234 created on GitHub
- Scope: telepad-core (script.sh `===TLSFILES===`, tls.rs), telepad-app, telepad-gui; depends on #233
- Labels: enhancement

## [2026-12-14] — feat(certs): Certificates page — TLS certificates served by each host (ports, STARTTLS, containers, SNI), kind, expiry and overview flags
- Issue #233 created on GitHub
- Scope: telepad-core (script.sh `===TLS===`, tls.rs), telepad-app (`Win::Certificates`, flag), telepad-gui (views/certs.rs), telepad-check `--certs`
- Labels: enhancement

## [2026-12-10] — Tested and merged: #223 review follow-up
- Branch `223-cursor-layers` (pointing hand over widgets in a window lying on a table): fmt, clippy,
  539 tests and the release build green; on Windows with the demo lab only, the OS cursor read over
  the Update Strategy checkboxes lying on the Hosts table rows (hand) and a row outside it (arrow).
  Merged through a pull request; #223 stays closed.

## [2026-12-10] — fix(ui): pointing hand over widgets in a window lying on a table (#223)
- Found by the post-merge review of #223: `widgets::no_hand` kept only a rect, so a table row's
  arrow-only area also took the hand away from checkboxes, radio buttons and dropdowns in an inner
  window lying over that table. `no_hand` now takes the layer (`LayerId`) too, and `hand_cursor`
  skips a rect only for a widget on that same layer.
- The `cursor_over` test helper runs 4 frames (an `Area` lays itself out invisibly on its first
  frame, and a frame's hit test uses the frame before); with 2 frames the area cases checked nothing.
  New assertion: a checkbox in a foreground area over a `no_hand` rect gets the hand (fails on the
  old code, passes now).
- Files: `crates/telepad-gui/src/widgets.rs`, `crates/telepad-gui/src/table.rs`, `docs/DEVELOPER_GUIDE.md`.
- Verified: fmt, clippy, `cargo test --workspace` (539), release build; demo lab on Windows: the
  Update Strategy window dragged over the Hosts rows: hand over its three checkboxes and Pause all,
  arrow over a row outside it. Not verified: macOS / Linux on screen (CI only).

## [2026-12-10] — Tested and merged: #223
- Branch `223-filter-row` synced with `main`; fmt, clippy `-D warnings`, `cargo test --workspace` (539 tests), `cargo build --release` green; no secrets in the diff
- Headless `telepad-check` against the demo lab (web-01, db-01 up; legacy-01 down: clear error within the timeout); no `TESTER_HOSTS` set, collection untouched by this change
- GUI on Windows 11 (release and debug builds, demo lab only), light and dark: filter box = Groups search box height, equal padding, funnel opens the value list and filters, filter row blue under the navy band, OS cursor checked per widget kind; `hosts-light.png` / `hosts-dark.png` retaken

## [2026-12-10] — fix(ui): padded filter box, own blue filter row, pointer cursor (#223)
- Issue #223 addressed on GitHub (branch `223-filter-row`)
- `table.rs`: filter row height unchanged (`row_h + BOX_INSET`); the box is a plain text box's height (`interact_size.y`, 20 px = the Groups search box) centred in the cell's filter band with the same padding on all four sides; funnel sized to the box; band painted with the new `Palette::filter_row` (light `#C6D6F2`, dark `#162440`) under the #218 navy titles
- Pointer cursor: `interact_cursor = PointingHand` in `light_visuals` / `dark_visuals` (egui 0.37 applies it to `Button` only); `widgets::hand_cursor` at the end of each frame gives the hand to other click-only widgets (checkboxes, radio, combo boxes, collapsing headers, clickable labels) when nothing set a cursor; `Area` backgrounds, table rows and non-sortable header titles (`widgets::no_hand`) keep the arrow; text fields keep the I-beam, resize edges theirs
- Docs: USER_MANUAL Tables (filter row), DEVELOPER_GUIDE themes / pointer cursor, AGENTS.md; screenshots `table-filtered.png` / `table-values.png` / `hosts-light.png` / `hosts-dark.png` retaken from the demo lab
- Verified: fmt, clippy `-D warnings`, `cargo test --workspace` (new: filter row colour / contrast test, cursor behaviour test on a real egui context); GUI on the demo lab, light and dark: box height = Groups search box, even padding, funnel opens the value list and picks a value; OS cursor read over checkbox (hand), search / filter box (I-beam), funnel / sortable header / button / sidebar page / group link (hand), table row / title bar / window body (arrow), window resize corner (own)
- Not verified: macOS / Linux; column resize handle cursor read (sets its own cursor before the fallback)

## [2026-11-30] — Telepad 0.9.18
- #224 Sidebar: flat page rows in Monitor / Containers / Tools sections, the page in front navy with an accent bar, an icon-only show / hide button, and **This computer files** below Portainers
- #225 Tab bars look like tabs: light blue (light theme) / dark blue (dark theme) tabs on a navy line, the shown tab navy (Authorized keys, database, query / result, file window, Stack page, editor)
- #226 **Config** page below Host Management: every configuration file, settings as a form or one JSON document (previewed, backed up, applied), **Export all…** / **Import…** of every setting as a zip; `telepad-check --export-config`

## [2026-11-30] — Tested and merged: #224, #225, #226
- #224 merged in PR #227, #225 in PR #228, #226 in PR #229 (CI green on Windows, Ubuntu, macOS, db-live, files-live); headless `telepad-check` against the demo lab unchanged (no `TESTER_HOSTS` set; nothing touches collection); GUI verified on Windows 11 as listed in the entries below

## [2026-11-30] — feat(config): Config page — every config file, edit by form or JSON, export / import all settings as a zip (#226)
- Issue #226 addressed on GitHub (branch `226-config`, stacked on `225-tabs` / `224-sidebar`)
- New core `config_bundle.rs` (`TelepadConfig` JSON `telepad/config` v1, `collect` / `parse` / `validate` with line numbers, `preview` per area, `apply_store`, `merge_workspaces` / `merge_paused`, `backup` via `VACUUM INTO`, zip `export_zip` / `read_zip`, `export_headless`); `Store::db_profiles` / `settings_all` / `apply_config_tables`; `History::all` / `contains`, serde on `history::Entry`; app `config.rs` (`ConfigPage`, `ConfigDraft`, `Form`, `CfgMsg` / `CfgEffect`), `update.rs` `config_msg` (reload view settings, strategy / paused hosts / workspaces through their writers, imported current layout opened like a workspace switch); `Win::Config` (`config`); runtime `run_config` (export zip on a thread); gui `views/config.rs` (Files / Settings / JSON tabs, preview with Merge / Replace, Apply with backup); sidebar **Config** below Host Management; `telepad-check --export-config <zip> [--with-history]`
- Answer in the issue: storage stays SQLite; JSON is the editable / exported form; no TOML
- Verified: fmt, clippy `-D warnings`, `cargo test --workspace` (6 core + 8 app tests new: round trip into empty databases, no secrets in the zip, refused zips / newer versions, Merge vs Replace, form only writes changed fields, bad JSON line, apply failure back to preview, strategy / paused hosts saved, imported layout opens); `telepad-check --export-config` on a demo copy; GUI on a demo copy (desktop locked, driven by UI Automation and Win32 messages): Files tab, Settings form → preview "Settings 1 changed" → Apply (theme switched at once, 3 `.bak` written), JSON tab, Import of a zip (preview, Merge, Apply: 4 backups incl. history, page stays open), Export all with history (zip with manifest / config / history; test file deleted)
- Not verified: macOS / Linux; a Replace import that removes Portainers or database connections on a real inventory (unit tests only); passwords / tokens re-entry after an import on a second machine

## [2026-11-30] — fix(ui): tab bars look like tabs, blue inactive tabs (#225)
- Issue #225 addressed on GitHub (branch `225-tabs`)
- `widgets::tab` / `tab_bar`, `Palette::tab` (light `#D6E4FB` / dark `#1A2A4C`, text contrast ≥ 4.5 tested), shown tab navy; used by Authorized keys, database window tabs, query and result tabs, file window Transfers / History, Portainer Stack page, editor file tabs
- Verified: fmt, clippy, tests (new contrast and "a tab is not a button" asserts); GUI light and dark on a demo copy (Authorized keys, file window)
- Not verified on screen: database and Stack page tab bars (no database / Portainer in the demo lab)

## [2026-11-30] — feat(ui): sidebar shortcut to this computer files, flat modern sidebar (#224)
- Issue #224 addressed on GitHub (branch `224-sidebar`)
- Sidebar in sections Monitor / Containers / Tools; `nav_button` flat rows (fixed icon column, navy shown page with an accent bar, hover tint, pointer cursor, accesskit label), `side_toggle` icon-only, `side_section`; **This computer files** below Portainers opens My Computer's file window
- Verified: fmt, clippy, tests; GUI expanded and folded, hover, shown state, the new entry opens / raises the local file window; screenshots `hosts-dark.png` / `hosts-light.png` retaken from the demo lab

## [2026-11-30] — feat(config): Config page - every config file and database, edit by form or JSON, export / import all settings as a zip
- Issue #226 created on GitHub
- Scope: telepad-core (config bundle, store, prefs, strategy), telepad-app, telepad-gui, telepad-check
- Labels: enhancement

## [2026-11-30] — fix(ui): tab bars look like tabs - light / dark blue inactive tabs, shared tab widget (Authorized keys, database, Stack page)
- Issue #225 created on GitHub
- Scope: telepad-gui (widgets, keys, database, portainer views)
- Labels: enhancement

## [2026-11-30] — feat(ui): sidebar shortcut to this computer files below Portainers; modern sidebar buttons and toggle
- Issue #224 created on GitHub
- Scope: telepad-gui (workspace sidebar, widgets)
- Labels: enhancement

## [2026-11-30] — fix(ui): table filter box padded inside its row, same height as the Groups search box, own blue filter row; pointer cursor on links and buttons
- Issue #223 created on GitHub
- Scope: telepad-gui (table, widgets)
- Labels: enhancement, accessibility

## [2026-11-30] — Telepad 0.9.17
- #216 Graphics section on host pages and My Computer: every graphics adapter with driver, VRAM, VRAM used, GPU load and power (NVIDIA via nvidia-smi, AMD on Linux via amdgpu, Windows adapters with their real VRAM size from the registry, macOS via system_profiler); `telepad-check` prints a GPU line per adapter
- #218 Light theme: table headers, the focused window's title bar, the shown page in the sidebar and the pager buttons use the dark theme's navy with white text
- #196 My Computer on Windows: NVMe / SATA drive temperatures as Disk 0, Disk 1, … when Windows gives them to a normal user (AMD graphics through ADLX is not used: licence)

## [2026-11-30] — Tested and merged: #218, #216
- #218 merged in PR #220, #216 in PR #221 (CI green on Windows, Ubuntu, macOS); see the entries below for what was and was not verified

## [2026-11-30] — feat(sensors): Graphics section — VRAM, load, driver, every adapter (#216)
- Issue #216 addressed on GitHub: new `gpu.rs`; script `===GPUINFO===` (daily: sysfs drm + lspci, macOS system_profiler) and `===GPULOAD===` (live: amdgpu); `nvidia-smi` asks bus id, driver, memory, load and power limit (falls back to the #193 query); Windows: WMI adapters + display class registry VRAM (slow tier, `keep_slow`); `HostReport::gpus` / `gpu_live` / `graphics()`, `StaticFacts::gpus`; Graphics table on host page and My Computer; `telepad-check` `GPU` lines
- Files: core `gpu.rs`, `lib.rs`, `model.rs`, `parse.rs`, `script.sh`, `strategy.rs`, `local.rs`, `local/sensors.rs`; check `main.rs`; gui `views/detail.rs`; docs
- Verified: fmt, clippy, tests (sysfs / BMC / VM filtering, macOS, nvidia extended + old, amdgpu join, Windows registry join, texts); `telepad-check --local` on Windows 11: RTX 3070 Ti 8.0 GiB / used / load / 10.6 W / 310 W, AMD Radeon 512 MiB; demo hosts (Alpine containers) show no section; GUI Graphics table present (read through UI Automation)
- Not verified: a Linux host with an AMD or NVIDIA card, macOS, an old NVIDIA driver (unit tests only); no manual screenshot of the section (the desktop was locked, input blocked)

## [2026-11-30] — fix(ui): light theme headers, title bars, sidebar page and pager buttons in navy (#218)
- Issue #218 addressed on GitHub: `Palette::nav` (fill `#1E3F8A`, hover `#1E4FB8`, light text) and the dark theme's `head` / focused `title` shared by both themes; focused title bar draws its text, icons, tab menu and tabs light; sidebar `nav_button` and pager buttons (`nav_small`) navy; light selection unchanged
- Files: `crates/telepad-gui/src/widgets.rs`, `views/workspace.rs`; `docs/USER_MANUAL.md`, `docs/images/hosts-light.png` (demo lab; demo hosts moved to ports 2401–2406 because Windows now reserves 2180–2379)
- Verified: fmt, clippy, tests incl. new `light_theme_uses_the_dark_navy` (contrast of every new pair); light theme on the demo lab (Hosts, My Computer, title bars focused / not focused, sidebar)
- Not verified on screen: the pager buttons (only database grids and Log info page, not reachable in the demo lab); covered by the contrast test

## [2026-11-30] — fix(ui): light theme table headers, title bars, sidebar page and pager buttons in the dark theme's navy
- Issue #218 created on GitHub
- Scope: telepad-gui (widgets, workspace, table)
- Labels: enhancement

## [2026-11-30] — feat(sensors): Graphics section — VRAM size and use, GPU load, driver, every adapter
- Issue #216 created on GitHub
- Scope: telepad-core (sensors / script.sh / parse), telepad-gui (detail), telepad-check
- Labels: enhancement

## [2026-11-30] — Tested and merged: #196 (drive temperatures; ADLX not used)
- Owner decision on #196: AMD graphics through ADLX is not done. The ADLX SDK licence (read 2026-11-30) requires distribution under an end-user licence that forbids copying and reverse engineering (§2c, §3), forbids use that needs a free-software licence (§4f), treats the SDK incl. headers and documentation as confidential (§12) and limits use to AMD hardware (§1.6) — incompatible with this public MIT / Apache project
- Drive-temperature branch merged with `Closes #196`

## [2026-11-27] — Telepad 0.9.16
- #201 Editor: the indentation Size is a field — type any size from 1 to 16 or pick 2 / 4 / 8 from its dropdown; files indented with 3 or 6 spaces keep their size
- #211 My Computer on Windows: Windows Update (pending from the local cache, last install), antivirus definitions, Virus & threat protection, Firewall & network protection and App & browser control On / Off with a security flag, and an Installed applications table; Ports in use right after Network

## [2026-11-27] — Tested and merged: #201, #211; #196 tested, partly done (not merged)
- Windows 11, release builds on the demo database (the owner's Telepad untouched), window captures + UI Automation; fmt, clippy `-D warnings`, `cargo test --workspace` green; CI green on Windows, Ubuntu, macOS
- #201 merged in PR #212, #211 merged in PR #213 (details in the issue comments)
- #196: drive temperatures on branch `196-drive-temps` (pushed, not merged): this PC's NVMe gives its temperature only to administrators, so no reading was seen; AMD ADLX not implemented — licence not read / not cleared, owner to decide
- Not verified: Portainer stack editor live (#201, same code as the file editor), third-party antivirus / firewall and Windows Server (#211, unit tests)

## [2026-11-27] — feat(local): My Computer — Windows security and update status, installed applications
- Issue #211 addressed on GitHub
- Files: core `local/security.rs` (new), `local.rs` (`collect(slow)`, `keep_slow`), `model.rs` (`Security`, `Antivirus`, `FirewallProfile`, `App`, `Maintenance::last_update`); app `msg.rs` (`CollectLocal { slow }`, `LocalCollected::slow`), `state.rs` (`Model::local_slow`), `update.rs`, `table.rs` (`FlagKind::Security`), `tests_local.rs`, `tests.rs`; gui `views/detail.rs` (Maintenance rows, Installed applications table, Ports in use after Network on My Computer, flags in the header), `icons.rs` (shield), `widgets.rs`, `runtime.rs`; `telepad-check` text output; `README.md`, `docs/USER_MANUAL.md`, `docs/crates/telepad-core.md`, `AGENTS.md`, `docs/images/my-computer-security.png`, `docs/images/my-computer-apps.png`
- Verified: fmt, clippy `-D warnings`, `cargo test --workspace`; `telepad-check --local [--json]` on Windows 11 (Defender on, definitions read with the +07:00 offset converted to UTC, 3 firewall profiles, SmartScreen, Windows Update offline search 0 pending / last install, 104 programs); release GUI on the demo db: Maintenance rows, Installed applications table (sort, filter), order Network → Ports in use → Sensors, live read 1.2 s, slow read 4.6 s
- Not verified: a third-party antivirus / firewall (none on the test PC; covered by unit tests), Windows Server without Security Center, a PC with security switched off (flag covered by tests), program names outside the console code page (`reg` output)

## [2026-11-27] — feat(editor): indentation Size as an editable field with a 2 / 4 / 8 dropdown
- Issue #201 addressed on GitHub
- Files: core `files/text.rs` (`Indent::MIN` / `MAX`, `parse_size`, `size_ok`), app `editor.rs` (`indent_allowed` refuses sizes outside 1–16), `tests_editor.rs`, gui `views/text_editor.rs` (`size_field`, ▾ submenu, menu closes only on outside click or a choice), `docs/USER_MANUAL.md`, `docs/DEVELOPER_GUIDE.md`, `docs/images/editor-indent.png`
- Verified: fmt, clippy `-D warnings`, `cargo test --workspace`; release build on the demo db (scratch Telepad, made-up `compose.yml` indented with 3 spaces): *Spaces: 3* detected, 20 + Enter stays red with "1 to 16" and is not applied, Esc restores 3, 6 + Enter → *Spaces: 6* with the file unchanged, dropdown 4 → *Spaces: 4*
- Not verified: Portainer stack editor (`embedded`, same menu code; demo stacks not running), a host over SFTP

## [2026-11-27] — feat(local): My Computer — Windows security and update status, installed applications
- Issue #211 created on GitHub
- Scope: local (core local.rs / platform.rs / model.rs; gui views/detail.rs; telepad-check --local)
- Labels: enhancement
- Owner decisions: Usage section and Disks Free column stay; Windows Update = pending from the local cache (offline search) + last install date; installed applications = Windows desktop programs from the Uninstall keys (no Store apps, Linux / macOS later); Ports in use moves directly after Network

## [2026-11-27] — feat(sensors): drive temperatures on Windows My Computer (#196, part)
- Issue #196 partly addressed on GitHub: NVMe / SATA drive temperature through `IOCTL_STORAGE_QUERY_PROPERTY` (drive opened without read / write access), `Disk <n>` rows named after the drive model, LibreHardwareMonitor drive rows de-duplicated, the #193 note names what is readable (GPU / drives)
- Not done: AMD graphics through ADLX — the ADLX SDK licence (`ADLX SDK License Agreement.pdf`, metadata title "Non-disclosure and limited use agreement", text not read) is not cleared for this MIT project; left for the owner
- Files: core `platform.rs` (`StorageProperty`, `storage_property`), `local/sensors.rs` (`drive_name`, `drive_temperatures`, `drive_sensors`, `merge(drives)`), `Cargo.toml` (windows-sys features); `docs/USER_MANUAL.md`, `docs/DEPENDENCIES.md`, `docs/crates/telepad-core.md`, `AGENTS.md`
- Verified: fmt, clippy `-D warnings`, `cargo test --workspace` (descriptor parsers, de-duplication, note); live on Windows 11: drive 0 opened and its model read without admin; its temperature query fails (error 1117) and Windows' own `Get-StorageReliabilityCounter` is refused to non-administrators too, so the row is left out silently as specified
- Not verified: a PC whose drive gives its temperature to a normal user

## [2026-11-27] — Telepad 0.9.15
- #193 Sensors: NVIDIA graphics cards (nvidia-smi) on hosts and on Windows My Computer; LibreHardwareMonitor readings when it happens to run; a note says why Sensors is empty (Windows without CPU / board temperatures, macOS)
- #198 My Computer reads in about 1.5 s instead of ~19 s with Docker Desktop (container IPs per network instead of inspecting each container)
- #203 Editor: click LF / CRLF to choose the line ending; click the encoding to Reopen or Save with another encoding; files that are not UTF-8 open (as Windows-1252) instead of being refused
- #204 Editor: Open… (Ctrl+O) opens another file of the same host or this computer as a new tab
- #205 Editor: keyboard shortcut styles — VS Code, Sublime Text, JetBrains, Notepad++, Emacs, nano — with go to matching bracket, copy all, cut / copy / delete line, mark, save as, insert a file and a searchable shortcut list

## [2026-11-27] — Tested: #203, #204, #205 (editor: line endings and encodings, Open…, shortcut profiles)
- Windows 11, release build, scratch Telepad (own database, made-up files; the owner's Telepad untouched), UI Automation + window captures; fmt, clippy `-D warnings`, `cargo test --workspace` green
- #203: a Windows-1252 file opens with the "Not UTF-8" line and é / € right; CRLF → LF and Windows-1252 → UTF-8 then Ctrl+S wrote exactly `name=café
price=5 €
` (UTF-8, LF); Reopen with Encoding ISO-8859-1 shows the expected mojibake; a UTF-16 LE file with BOM is detected
- #204: Ctrl+O and Open… list the folder in the in-window dialog; a picked file opens as a new tab
- #205: profile picker (all six); nano Ctrl+K cuts the line, Ctrl+S saves, Ctrl+G opens the shortcut list, Alt+U undid the cut; Emacs Ctrl+X (status "Ctrl+X –") Ctrl+S saves; VS Code Ctrl+X without a selection cuts the line, Ctrl+Shift+\ jumps from `{` (line 1) to `}` (line 3), Ctrl+Shift+S Save as wrote `copy.js` and renamed the tab, Ctrl+Shift+I inserted `sub/part.txt` at the cursor
- Fixed during testing (#205): keys typed with Shift (`|` on `\`, `_` on `-`, `?` on `/`, `%` on `5`) now match by the key pressed; egui reports Ctrl / Shift / Alt on their own as key presses, which cancelled two-key shortcuts — they are ignored now (unit tests for both)
- Not verified: other nano Alt shortcuts (Alt+G, Alt+6, Alt+A, Alt+R) — a Chrome extension on the test PC holds Alt+G as a system-wide hotkey, so they were not sent (matcher covered by unit tests); a host over SFTP (only this computer); Linux / macOS (CI builds)
- Test note: a first test click landed outside Telepad (in VS Code; nothing changed); every later input was guarded to Telepad being in front

## [2026-11-27] — feat(editor): keyboard shortcut profiles — VS Code, Sublime, JetBrains, Notepad++, Emacs, nano — with go to line, matching bracket, copy all
- Issue #205 created on GitHub
- Scope: editor (gui keymap + text_editor.rs; core files/text.rs; app editor.rs; settings ui_editor_keymap); depends on #204
- Labels: enhancement
- Owner decisions: split into #203 / #204 / #205; Helix (modal) dropped; open dialog on the same side as the file window

## [2026-11-27] — feat(editor): open another file from the editor on the same host or this computer
- Issue #204 created on GitHub
- Scope: editor (app editor.rs / files.rs; gui text_editor.rs)
- Labels: enhancement

## [2026-11-27] — feat(editor): clickable line ending and encoding in the status bar — LF / CRLF, Reopen / Save with Encoding
- Issue #203 created on GitHub
- Scope: editor (core files/text.rs, edit.rs; app editor.rs; gui text_editor.rs; encoding_rs)
- Labels: enhancement

## [2026-11-27] — feat(editor): indentation Size as an editable field with a 2 / 4 / 8 dropdown
- Issue #201 created on GitHub
- Scope: editor (gui views/text_editor.rs, core files/text.rs Indent, app editor.rs; manual)
- Labels: enhancement

## [2026-11-27] — Tested and merged: #198 My Computer read speed
- Windows 11, release build: fmt, clippy `-D warnings`, `cargo test --workspace` (core 248, app 220, gui 20)
- `telepad-check --local`: 19.2 s → 1.6 s; networks, IPs and Docker-socket flag of all 49 containers identical to the old `docker inspect` output
- GUI on a scratch inventory (UI Automation + window capture): My Computer "took 1.3s", 16 compose stacks, IPs with network names, stopped containers without IP — same as before the fix
- Remote: `script.sh` unchanged (dockercenter: `inspect` of 87 running containers 0.12 s, measured read-only with the owner's OK)
- Not verified: Podman on Windows (not installed; its path is unchanged)

## [2026-11-27] — fix(local): My Computer read takes ~19 s on Windows (#198)
- Issue #198 addressed on GitHub (branch `198-local-docker-speed`)
- Cause: `docker inspect` of every container; Docker Desktop takes ~0.45 s (up to 3 s) per running container
- Fix (Windows My Computer, Docker only): network names and mounts from `docker ps -a --format '{{.ID}}|{{.Networks}}|{{.Mounts}}'`, IPs from one `docker network inspect` over all networks; `local::docker_net_lines` builds the same `id|net=ip |mounts` lines, so `parse_docker` is unchanged; stopped containers keep their network names with an empty IP; Podman keeps `inspect`
- Remote hosts: measured on dockercenter (owner approved, read-only): `inspect` of 87 running containers 0.12 s, `network inspect` 0.08 s → `script.sh` unchanged
- Files: core `local.rs` (+ test with made-up containers); `AGENTS.md`
- Verified: fmt, clippy `-D warnings`, `cargo test --workspace`; `telepad-check --local` 19.2 s → 1.6 s on the test PC; networks, IPs and socket flag of all 49 containers identical to the old `inspect` output
- Not verified: Podman on Windows (not installed; its path is unchanged)

## [2026-11-27] — fix(local): My Computer read takes ~19 s on Windows — docker inspect of every running container
- Issue #198 created on GitHub (found while testing #193)
- Scope: local (core local.rs docker(), parse.rs; maybe script.sh DOCKERNET)
- Labels: bug
- Measured: `docker inspect` of 49 containers (44 running) 18.3 s; `docker network inspect` of all 19 networks 0.15 s

## [2026-11-27] — feat(sensors): driver-free Windows sensors — AMD graphics via ADLX, NVMe drive temperature
- Issue #196 created on GitHub (follow-up of #193, owner decision: no kernel driver, no third-party program)
- Scope: sensors (core local/sensors.rs, platform.rs FFI; manual)
- Labels: enhancement
- Note on the issue: check the ADLX licence before adding a binding

## [2026-11-27] — Tested and merged: #193 GPU and Windows sensors
- Owner decisions during testing: test on My Computer only (no hosts); keep reading LibreHardwareMonitor if it runs but never suggest it (note texts, manual and docs changed on the branch); CPU / board temperatures on Windows need a kernel driver, which Telepad will not ship; vendor-native driver-free sources (AMD ADLX, NVMe temperature) go to a follow-up issue
- Windows 11 (AMD Ryzen 7 7700X, MSI MS-7D76, RTX 3070 Ti, not administrator), release build: fmt, clippy `-D warnings`, `cargo test --workspace` (core 247, app 220, gui 20); `telepad-check --local` and `--json`: GPU 0 temperature, fan %, power and the note; GUI on a scratch inventory via UI Automation and window captures: My Computer ▸ Sensors shows the note (no other program named), Fans with 0 % and the fan drawing, Temperatures, Power
- Not verified: LibreHardwareMonitor running (owner declined third-party software; row mapping, NVIDIA de-duplication and merge covered by unit tests); a Linux host with an NVIDIA GPU and macOS (fixture tests; owner scoped testing to this computer); other targets not installed (CI builds Linux / macOS)

## [2026-11-27] — feat(sensors): GPU and Windows sensors, and why Sensors is empty (#193)
- Issue #193 addressed on GitHub (branch `193-sensors`)
- Hosts and Linux My Computer: new guarded `===NVIDIA===` section (`nvidia-smi`, timeout 10 s, no sudo) → GPU temperature, fan % and power next to the hwmon sensors; hosts without `nvidia-smi` unchanged
- Windows My Computer: `nvidia-smi`, then LibreHardwareMonitor's WMI namespace only if it happens to run (owner decision during testing: Telepad never needs or suggests another program, no message or manual text recommends it), then the `sysinfo` thermal zone; LibreHardwareMonitor's NVIDIA rows dropped when `nvidia-smi` reported the GPU; a direct WMI thermal-zone query tells "needs administrator" from "this PC publishes none" for the note
- `HostReport::sensors_note` (macOS: "not available on macOS"; Windows: "this PC publishes no CPU or board temperatures to Windows (reading them needs a hardware driver, which Telepad does not install)" or "… only to administrators"); new `SensorKind::FanPercent` / `Power` with `SensorKind::format`; Sensors view shows the note, GPU fan % in Fans, a Power table; `telepad-check` prints units and the note
- Files: core `script.sh`, `parse.rs` (+ fixtures `nvidia_gpu.txt`, `macos_nosensors.txt`), `model.rs`, `local.rs`, `local/sensors.rs` (new), `Cargo.toml` (`wmi` 0.18.4, Windows only, no new `windows` version); gui `views/sensors.rs`; check `main.rs`; `docs/USER_MANUAL.md` (My Computer wording fixed, new "Sensors on each computer", troubleshooting row), `docs/DEPENDENCIES.md` (wmi), `docs/crates/telepad-core.md`, `AGENTS.md`
- Verified: fmt, clippy `-D warnings`, `cargo test --workspace` (core 247, app 220, gui 20); `telepad-check --local` on Windows 11 (MSI MS-7D76, RTX 3070 Ti, not administrator): GPU temperature / fan / power shown with the "only the GPU is readable …" note
- Not verified yet: GUI (tester); LibreHardwareMonitor running (not installed here; covered by unit tests of the row mapping and merge); a Linux host with an NVIDIA GPU (fixture test only); macOS (fixture test only)
- No screenshot: the Sensors section only has data on a real PC, and manual screenshots come from the demo lab
- Found (not part of #193): `telepad-check --local` takes ≈ 19 s on this PC, same on `main`

## [2026-11-27] — feat(sensors): GPU and Windows sensors — nvidia-smi, LibreHardwareMonitor on Windows, and why Sensors is empty
- Issue #193 created on GitHub
- Scope: sensors (core script.sh, parse.rs, local.rs; gui views/sensors.rs; telepad-check --local; manual)
- Labels: enhancement
- Found: My Computer on an MSI MS-7D76 PC shows no sensors because WMI MSAcpi_ThermalZoneTemperature is "Not supported" (not an administrator problem); Linux NVIDIA GPUs and macOS also show none

## [2026-11-27] — docs: one page per crate and a guide to the outside libraries
- Documentation only, no release
- New docs/crates/telepad-core.md, telepad-app.md, telepad-gui.md, telepad-check.md: role, dependencies, rules, modules by area, how the other crates use it, how to extend it, tests (telepad-check: commands and exit codes)
- New docs/DEPENDENCIES.md: every direct outside library (eframe / egui, egui_extras, rfd, arboard, rusqlite, serde, thiserror, regex, ureq, semver, self-replace, zip, sha2, rustls, keyring, mysql, postgres, csv, calamine, rust_xlsxwriter, pdf-writer / ttf-parser / miniz_oxide, ssh-key, the RustCrypto key crates, p12-keystore, pgp, sysinfo, windows-sys, winresource) — what, who, where, when, why, how; usages checked against the source
- DEVELOPER_GUIDE "Crates" links the crate pages and DEPENDENCIES.md; README and AGENTS (docs convention) link them too

## [2026-11-26] — docs: refreshed README and user manual, new developer guide
- Issues #187 and #188 addressed (documentation only, no release)
- README: "Tour of 0.9.3" replaced by a tour without version numbers; new screenshots; link to the developer guide
- Manual: 30+ new screenshots from a demo lab (made-up hosts, keys, stacks on loopback / documentation addresses, a local Portainer CE and Docker-in-Docker engines); more detail on groups and clusters (columns, example, where they are kept), Docker / Podman (how each stack is managed), Docker Swarm and Kubernetes (what a host needs, how to read the pages), a new "Container management at a glance", Portainers (step-by-step setup, what Telepad can change and through which API call, status messages), Authorized keys and Host Management (typical jobs); version wording removed; stale screenshots (workspace-restored, sql-log) removed, the rest retaken
- New docs/DEVELOPER_GUIDE.md: crates, Model–View–Update with a real end-to-end example (#183), egui as used here, inner windows and workspaces, the table component (Col / Spec / show / controlled / Output), the searchable value list, paging and continuous mode, the editor (layouter, cached spans, schemes, indentation, embedded editor, adding a language / scheme), authorization (SSH options, tunnels, OS password store services), the Portainer client (hand-written HTTP, rustls Pin verifier, token, API calls and confirmations), persistence and testing; code names checked against the source
- Linked from README, CONTRIBUTING and AGENTS; #181–#183 rows set to closed
- Found while taking screenshots (not fixed here): the My keys File column is too narrow to show file names

## [2026-11-26] — Telepad 0.9.14
- #180 A database from a newer Telepad: a clear screen with Update Telepad, Open the database folder, Copy the message; newer but compatible databases open (minimum compatible schema stored)
- #181 Readable secondary text: near white in the dark theme, near black in the light theme
- #182 Editor indentation: tabs / spaces, size 2 / 4 / 8, convert and re-indent
- #183 Editor colour schemes (Dark Modern, Light Modern, Monokai, Solarized, Red, …) and a language picker with Auto detect

## [2026-11-26] — feat(editor): colour schemes and a language picker for syntax highlighting
- Issue #183 addressed on Windows
- Files: telepad-gui `editor_theme.rs` (new: 11 schemes — Dark Modern, Dark, Light Modern, Light, Monokai, Solarized Dark / Light, Red, Tomorrow Night Blue, Quiet Light, High Contrast; `apply`, `current`, `set`), `views/text_editor.rs` (editor drawn with the scheme, `scheme_menu` / `scheme_list`, `lang_menu` with Auto detect, embedded editor: language and scheme), `views/panels.rs` (☰ ▸ Settings ▸ Editor colours), `views/portainer.rs`, `app.rs`, `icons.rs` (PALETTE); telepad-core `store.rs` (`UiPrefs::editor_scheme`, setting `ui_editor_scheme`); telepad-app `msg.rs` / `update.rs` / `state.rs` (`Msg::SetEditorScheme`), tests; manual
- Verified: fmt, clippy, tests (every scheme: text and line numbers ≥ 4.5 : 1, every token ≥ 3 : 1, selection visible, dark flag matches; follow / chosen / unknown key; saved setting round trip; SetEditorScheme saves once); GUI: picker in the Portainer stack editor, Monokai applied, language Shell then Auto detect (YAML), Monokai kept after a restart, ☰ ▸ Settings ▸ Editor colours; owner's setting put back to Follow app theme

## [2026-11-26] — feat(editor): change indentation — tabs / spaces, size 2 / 4 / 8, convert and re-indent
- Issue #182 addressed on Windows
- Files: telepad-core `files/text.rs` (`Indent`, `Indent::detect`, `convert_indent`), telepad-app `editor.rs` (`EdTab::indent`, `EdMsg::SetIndent` / `ConvertIndent`, `indent_allowed`), `tests_editor.rs`; telepad-gui `views/text_editor.rs` (status bar / embedded header menu, Tab uses the tab's indent, embedded indent re-detected when the text is replaced); manual
- Verified: fmt, clippy, tests (core: tabs ↔ spaces, 4 → 2, 2 → 4, partial runs, CRLF, selection; app: set, convert, unsaved, YAML refuses tabs, selected lines); GUI: Portainer stack editor menu (tabs off for YAML), Re-indent 2 → 4, Reload brings back the text and Spaces: 2. Undo after a conversion goes through egui's undo history (not one strict step when typed right after)

## [2026-11-26] — fix(ui): grey secondary text too faint — lighter in the dark theme, darker in the light theme
- Issue #181 addressed on Windows
- Files: telepad-gui `widgets.rs` (dark text #dde1e7, dark weak #aeb6c2, light weak #475569, palette grey; test: weak text ≥ 4.5 : 1 and normal text ≥ 7 : 1 on window, panel, stripe, input, code, button and title fills, weak still distinct), `views/docker.rs`, `docker_overview.rs`, `files.rs` (hard-coded greys → palette grey); manual
- Verified: fmt, clippy, tests; screenshots in the light and dark themes (Portainer page header, tables)

## [2026-11-26] — feat(editor): colour schemes (Dark Modern, Light Modern, Monokai, Solarized, Red, …) and a language picker for syntax highlighting
- Issue #183 created on GitHub
- Scope: editor (text_editor.rs, syntax.rs, settings)
- Labels: enhancement

## [2026-11-26] — feat(editor): change indentation — tabs / spaces, size 2 / 4 / 8, convert and re-indent
- Issue #182 created on GitHub
- Scope: editor (files/text.rs, editor.rs, text_editor.rs)
- Labels: enhancement

## [2026-11-26] — fix(ui): grey secondary text too faint — lighter in the dark theme, darker in the light theme
- Issue #181 created on GitHub
- Scope: ui (widgets.rs theme visuals)
- Labels: bug

## [2026-11-26] — Tested and merged: #180 Update Telepad on a database from a newer Telepad, compatible newer schemas
- Issue #180 addressed on Windows: `store::NewerSchema` error (also preference.db, history.db, update.db), read-only check before opening for writing, `schema_meta.min_compatible` written on open (telepad.db minimum 5: schema 6 is additive), compatible newer files open without migrating or rewriting the version, status-bar note; fatal screen with Update Telepad (default release source, SHA-256 check, Restart now), Open the database folder, Copy the message; `telepad-check` prints the same advice; Replace import deletes only hosts missing from the import (kept hosts never cascade Portainers / unknown tables)
- Files: telepad-core `store.rs`, `history.rs`, `prefs.rs`, `strategy.rs`, `lib.rs`; telepad-app `msg.rs`, `state.rs`, `update.rs`, `tests.rs`; telepad-gui `views/mod.rs`, `views/panels.rs`, `runtime.rs`; telepad-check; manual
- Verified: fmt, clippy, all tests; copies of the database in a temp folder: schema 99 (minimum 99) → fatal screen, Update Telepad checks and says 0.9.13 is the latest, `telepad-check` prints the explanation; schema 7 (minimum 5, extra table) → opens with 56 hosts and the status-bar note, afterwards still schema 7 with the extra table and its row. Builds released before this (0.9.11 and older) still show the old error

## [2026-11-26] — #180 updated: compatible open of newer schemas
- Owner asked for a button to fix the schema; added to #180: Update Telepad stays the button, plus a stored minimum compatible schema so additive changes (like schema 6) open in older builds
- Title now: fix(store): Update Telepad on a database from a newer Telepad, and open newer but compatible schemas

## [2026-11-26] — fix(store): explain a database written by a newer Telepad and offer Update Telepad instead of a dead end
- Issue #180 created on GitHub
- Scope: store / fatal screen / update
- Labels: bug

## [2026-11-26] — Telepad 0.9.13
- #173 Portainer stack and container actions through the Portainer API: start / stop / delete stacks; start / stop / kill / restart / pause / resume / remove containers; the stack editor in Telepad's text editor with a Variables page (.env file or paste) and Update the stack (review, changed-stack check); every change logged in history.db
- #176 Stack page with Containers and Editor tabs: double-click a stack on a Portainer page, or Open stack on a host page

## [2026-11-26] — feat(portainer): Stack page with Containers and Editor tabs, Open stack on host pages
- Issue #176 addressed on Windows (stacked on #173)
- Files: telepad-app `portainer.rs` (StackTab, Origin, StackRef, stack_refs, open_stack, OpenStackFor, pending open, chooser), `state.rs`, `tests_portainer.rs`; telepad-gui `views/portainer.rs` (stack header, tabs, containers tab, double-click, chooser), `views/docker.rs` / `docker_overview.rs` (Open stack), `runtime.rs`; docs (manual, AGENTS)
- Verified: fmt, clippy, all workspace tests (new: open from a Portainer page and from a host by name, read-first, chooser, tab switch keeps edits, delete closes the page)
- Tested and merged: GUI on Windows (double-click opens the Stack page, both tabs, host link, Open stack from the dockercenter host page); chooser by behaviour test only

## [2026-11-26] — Tested and merged: #173 Portainer stack and container actions, stack editor, Variables page
- Issue #173 addressed on Windows: stack start / stop / delete, container start / stop / kill / restart / pause / resume / remove, the stack editor in Telepad's text editor, the Variables page with .env import and paste, Update the stack with review and changed-stack check, all through the Portainer API with the user's token; history.db kind `portainer`
- Files: telepad-core `portainer.rs`, `history.rs`, `db/secret.rs`, fixtures `stack.json` / `containers.json`; telepad-app `portainer.rs`, `workspace.rs`, `state.rs`, `tests_portainer.rs`; telepad-gui `views/portainer.rs`, `views/text_editor.rs` (`embedded`), `views/workspace.rs`, `views/mod.rs`, `runtime.rs`; telepad-check `--stack`; docs (manual, README, SECURITY, AGENTS)
- Verified: fmt, clippy, 476 tests; GUI against the owner's Portainer 2.45.4 on the dev stacks only (container restart / start / pause / resume, kill dialog, stack stop / start, delete dialog, editor find, update with a variable, 409 during deploy, Variables page paste / bad line / file dialog, unsaved close)
- Not verified: macOS / Linux (CI), Swarm and git stacks live

## [2026-11-26] — feat(portainer): Stack page with Containers and Editor tabs, opened by double-click on a stack or Open stack on the host page
- Issue #176 created on GitHub
- Scope: portainer (app, gui: Portainer page, host page Docker section)
- Labels: enhancement

## [2026-11-26] — Telepad 0.9.12
- #163 Group / Cluster cells and card links open "Hosts - [name]"
- #167 Blue-grey (slate) light theme; navy title bar, table header and selection in the dark theme
- #168 Snap layouts: window edges, corners, a layout picker at the top, and on the maximize button
- #169 Back from "Hosts - [name]" to the page it was opened from
- #170 Filter boxes: the funnel opens a searchable list of the column's values
- #171 Portainers page and "Portainer - [name]": environments and stacks, read-only through an SSH tunnel (schema 6)

## [2026-11-26] — Tested and merged: #163, #167, #168, #169, #170, #171
- Issues #163 (group / cluster links on Hosts pages and cards), #167 (blue-grey light theme, navy dark title / header / selection), #168 (snap layouts while dragging and on the maximize button), #169 (Back from Hosts - [name] to the page it was opened from), #170 (filter box funnel opens a searchable value list), #171 (Portainers page and Portainer - [name], read-only through an SSH tunnel, token in the OS password store, certificate pinned on first use; schema 6) addressed on Windows
- Files: telepad-core `portainer.rs` (new), `store.rs`, `config.rs`, `db/secret.rs`, fixtures `tests/fixtures/portainer/`; telepad-app `portainer.rs`, `tests_portainer.rs` (new), `sets.rs`, `workspace.rs`, `grid.rs`, `update.rs`, `state.rs`, `msg.rs`; telepad-gui `views/portainer.rs` (new), `table.rs`, `widgets.rs`, `views/workspace.rs`, `overview.rs`, `cards.rs`, `runtime.rs`; telepad-check `--portainer`; docs (manual, README, SECURITY, AGENTS)
- Verified: fmt, clippy -D warnings, 470 tests; GUI on Windows (filter value list on Hosts tables, set links in tables and cards, Back, snap by edge / picker / maximize flyout and drag-out size, light and dark theme, Portainers list / Add / Test / page) and `telepad-check --portainer` against a real Portainer 2.45.4 (5+ environments, stacks, pinned certificate); a fake token gives "Token rejected (401)"
- Not verified: the value list on the database grid (unit-tested), macOS / Linux (CI)

## [2026-11-26] — feat(portainer): Portainers page — register Portainer servers with an API token, per-Portainer page with environments and stacks (read-only, SSH tunnel)
- Issue #171 created on GitHub
- Scope: portainer (core client, store, app, gui pages)
- Labels: enhancement

## [2026-11-26] — feat(ui): filter box trailing funnel icon opens a searchable value dropdown (select2 style)
- Issue #170 created on GitHub
- Scope: ui (table component, grid)
- Labels: enhancement

## [2026-11-26] — feat(hosts): click the Hosts - [group / cluster] title to go back to its parent page
- Issue #169 created on GitHub
- Scope: ui (workspace, sets)
- Labels: enhancement

## [2026-11-26] — feat(ui): Windows 11-style snap layouts when dragging inner windows
- Issue #168 created on GitHub
- Scope: ui (workspace)
- Labels: enhancement

## [2026-11-26] — fix(ui): light theme blue-grey palette for sidebar, buttons, headers and title bars; dark blue title and table header in dark theme
- Issue #167 created on GitHub
- Scope: ui (widgets, workspace, panels)
- Labels: enhancement

## [2026-11-25] — Telepad 0.9.11
- **Tables fill their page** (#156): every table sizes its columns like the Hosts table. Spare width goes to
  long text, columns shrink toward their titles on narrow pages, then the table scrolls sideways. A width you
  drag stays until double-click or **Auto-fit columns**, and button columns keep their buttons.
- **Header heights** (#156, #164): the filter box, the title row and the data rows are the same height.
- **Hosts page** (#157): "By group" is gone. The Group and Cluster columns are shown by default and sort on a
  header click (also in the cards' Sort by). Cards are all the same height, and a click anywhere on a card opens
  the host page.
- **Groups and clusters by drag and drop** (#160): drag a group or cluster by its ⋮⋮ handle to reorder it. The
  order is saved at once, and Ungrouped / No cluster stays last.

## [2026-11-25] — Tested and merged: #164 (PR #165)
- Tested on Windows 11 with a release build against the real inventory (view only), using pixel scans of
  screenshots. At 2× zoom: filter box 51 px, title band 51 px, row 52 px. CI passed on Windows, macOS and Linux.
  The issue was closed with a test comment.

## [2026-11-25] — fix(ui): table filter box is as tall as the title and data rows (#164)
- Issue #164 addressed on GitHub (branch `164-filter-height`)
- `telepad-gui/src/table.rs`:
  - The filter `TextEdit` gets `min_size(width, row_h + BOX_INSET)`, centred text (`align(LEFT_CENTER)`) and a
    whole-point margin. egui draws a text box's frame about 2.5 pt inside the space it gets, so the filter row
    takes `BOX_INSET` = 3 pt more and the header grows by the same amount; the title band is unchanged.
  - Columns without a box get a slot of the same height instead of `add_space`, so every title is level.
- Verified: fmt, clippy, tests. Measured by pixel scan:
  - Groups (26 pt rows) at 2× zoom: filter box 51 px, title band 51 px, row 52 px.
  - Hosts at 100 %: filter box about 26 pt, title about 26 pt, rows 24 pt plus gap.

  Before the fix: filter box about 20 pt, title area about 30 pt, row about 27 pt at 200 %. The 2× zoom stood
  in for the 200 % screen, which is no longer attached.

## [2026-11-25] — fix(ui): table filter box is shorter than the title and data rows; make them the same height
- Issue #164 created on GitHub (follow-up to #156: filter box about 20 pt vs title about 30 pt and rows about 27 pt
  on Hosts at 200 %)
- Scope: telepad-gui (table.rs header layout)
- Labels: bug

## [2026-11-25] — feat(hosts): click a host's group or cluster on the Hosts page to open its hosts page
- Issue #163 created on GitHub
- Scope: telepad-gui (views/overview.rs Group / Cluster cell click, views/cards.rs links)
- Labels: enhancement

## [2026-11-25] — Tested and merged: #160 (PR #161)
- Tested on Windows 11 with a release build. The GUI was driven by mouse automation and checked with
  screenshots.
- Throwaway inventory: groups dragged in both directions, the order survives a restart, and a column sort hides
  the handles and shows the hint.
- Real inventory, view only: the Clusters page shows the handles, and a row click still opens the hosts page.
- CI passed on Windows, macOS and Linux, plus `db-live` and `files-live`. The issue was closed with a test
  comment.

## [2026-11-25] — feat(hosts): reorder groups and clusters by drag and drop (#160)
- Issue #160 addressed on GitHub (branch `160-sets-drag`)
- `telepad-app/src/sets.rs`: `StMsg::MoveTo { kind, name, to }`: the set moves to `to` (counted as
  `table::drop_index`). The change shows at once and the whole order is saved in one `StEffect::Order`. A drop
  onto its own place, or an unknown name, saves nothing.
- `telepad-gui/src/views/sets.rs`: a ⋮⋮ handle in the name cell (`set_grip`) and a drop line plus move on
  release (`set_drop_target`), as on the Hosts page. No handle or drop on Ungrouped / No cluster. The handles
  are hidden while the list is searched, filtered or sorted, with a hint.
- Owner's choice left open in the issue: the ⌃ / ⌄ buttons are kept as the keyboard way to move a set.
- Verified: fmt, clippy, tests (new `a_dragged_set_moves_before_or_after_another_and_the_order_is_saved_once`).
  GUI on Windows with a throwaway inventory: Web dragged below Data and back above it, the order survives a
  restart, and the handles hide with a hint when sorted. Docs updated: manual (Groups and clusters) and AGENTS.md.

## [2026-11-25] — feat(hosts): reorder groups and clusters by drag and drop, like the Hosts page
- Issue #160 created on GitHub
- Scope: telepad-app (sets.rs move / order), telepad-gui (views/sets.rs drag handle and drop target)
- Labels: enhancement

## [2026-11-25] — Tested and merged: #156, #157 (PR #158)
- Tested on Windows 11 with a release build against the real inventory (read-only). The GUI was driven by mouse
  and keyboard automation and checked with screenshots.
- Pages checked: Groups, the dockerho and My Computer Docker tables, Ports in use (wide and narrow), the Log info
  header, Hosts with Group / Cluster on by default and the Group sort, and the cards (equal height, a click opens
  the host).
- CI passed on Windows, macOS and Linux, plus `db-live` and `files-live`. Both issues were closed with test
  comments.

## [2026-11-25] — feat(ui): Hosts cards — equal height, whole-card click; Group / Cluster sort instead of By group (#157)
- Issue #157 addressed on GitHub (branch `157-cards-sort`, on top of #156)
- `telepad-app`:
  - `table.rs`: `SortKey::Group` / `Cluster` (A to Z, hosts without one last), also in `ALL` for the cards'
    Sort by picker.
  - `sets.rs`: `hosts_by_group` removed, and `hosts_columns` defaults to Group and Cluster.
- `telepad-gui`:
  - `views/mod.rs`: the "By group" checkbox is gone.
  - `views/overview.rs`: Group / Cluster columns are sortable, and `TableView::by_group` is removed.
  - `views/sets.rs`.
  - `views/cards.rs`: every card is as tall as the tallest (measured each frame), and a click anywhere on a card
    opens the host.
- Verified: fmt, clippy, tests (new `group_and_cluster_columns_sort_on_a_header_click_and_show_by_default`); GUI
  on Windows: Group / Cluster checked by default, Group header sort, cards with equal height and Sort by Group,
  and a card click opens the host page.

## [2026-11-25] — fix(ui): every table fills its page; title row and filter box have the same height (#156)
- Issue #156 addressed on GitHub (branch `156-table-fill`)
- `telepad-gui/src/table.rs`:
  - `fill_widths` and a kept `Layout` (the #143 rules for every table): spare room goes to the long text
    columns, and narrow pages shrink columns toward their titles, then scroll sideways.
  - Dragged widths stay until double-click or Auto-fit (new header menu item).
  - Button columns reserve their content width, and the last fitted column fills to the edge.
  - The filter box gets vertical margin so it is as tall as the title row (header = 2 × row + spacing).
- `views/sets.rs`: the Groups / Clusters table has fitted columns instead of fixed 60 / 250 pt ones.
- Verified: fmt, clippy, tests (3 new `fill_widths` tests); GUI on Windows with screenshots: Groups, dockerho
  Docker tables (wide and narrow), Log info header.

## [2026-11-25] — feat(ui): Hosts cards with equal height and whole-card click, sortable Group / Cluster columns instead of By group, shown by default
- Issue #157 created on GitHub
- Scope: telepad-app (table.rs SortKey Group / Cluster, sets.rs), telepad-gui (Hosts toolbar, cards, overview)
- Labels: enhancement
- Owner decision: "By group" is removed, no Group by dropdown; Group / Cluster columns sort on a header click

## [2026-11-25] — fix(ui): simple tables do not fill the page like Hosts, and header title / filter heights are unbalanced
- Issue #156 created on GitHub
- Scope: telepad-gui (table.rs widths and header layout; docker, ports, sets views)
- Labels: bug

## [2026-11-25] — Telepad 0.9.10
- **Tables** (#153): every table is built from one component, simple or paged. Every table sorts on a header
  click and has a filter row above the titles (contains, `=x`, `!x`, `>x` / `<x` with units such as `>50` for
  `75%`, `NULL`, `!NULL`). The right-click menu shows the table's own commands first, then **Filter by**,
  **Clear All Filters**, **Export as CSV / Excel (.xlsx) / PDF** and **Copy as JSON**. These cover every
  filtered and sorted row on every page. A PDF with more than 5000 rows asks first. Columns fit their text, and
  wide tables scroll sideways.
- **Table headers** (#151): headers have their own colour band with a line under it. Sortable titles light up
  on hover, and the sort arrow sits at the right edge of the title.
- **Pager** (#152): the record info is on the left; Rows per page, « ‹ Page › » and a **continuous mode**
  toggle are on the right. In continuous mode, rows load as you scroll; the database grid fetches the next
  server page, and unsaved edits stay. The footer wraps in narrow windows.

## [2026-11-25] — Tested and merged: #153, #151, #152 (PR #154)
- Tested on Windows 11 with a release build against the real inventory (read-only). The GUI was driven by
  mouse and keyboard automation and checked with screenshots.
- Pages checked: Hosts, the dockerho host page, the file window, Authorized keys, Log info, and the database
  grid (tire-mariadb, nothing posted), in dark and light themes. Exports were opened and checked: CSV with BOM
  (57 lines), xlsx (57 rows, autofilter), PDF (2 pages, landscape).
- CI passed on Windows, macOS and Linux (check and package builds), plus `db-live` and `files-live`. All three
  issues were closed with test comments.
- Fixed while testing (`b4eca1d`):
  - Hosts filter boxes lost focus after one character.
  - Right-click Filter by took the first column instead of the clicked one.
  - Simple-table columns stayed squeezed.
  - PDF column titles were cut short.
  - The pager's right-hand controls wrapped out of sight.

## [2026-11-25] — feat(ui): pager footer — record info left, controls right, continuous mode (#152)
- Issue #152 addressed on GitHub (branch `152-pager-continuous`, on top of #151)
- `telepad-app/src/pager.rs`: continuous mode (`toggle`, `start_mode` < 768 pt, `more`, `wants_more` with the
  500-row auto-fill cap, `size_label` "Rows per load"), `reset` also resets the loaded rows; `db.rs`:
  `DbMsg::DataMore` adds the next server page (one request at a time, `appending` / `exhausted`), edits keep their
  rows, the mode switch reloads the first page; `widgets::pager_bar`: record info left, Rows per page | « ‹ Page ›
  » | ∞ / numbered-list toggle right-aligned (wraps when narrow); `table.rs` reports `near_bottom` / `fits`
  (within 80 pt of the bottom, as wtbapp); Log info and in-memory paged tables load more on scroll
- Verified: fmt, clippy, tests (pager continuous / narrow start, database append test). Not verified on screen
  (session locked)
- Docs: manual (Tables ▸ Pager footer, Log info and Data tab pager), AGENTS.md (`pager.rs` row)

## [2026-11-25] — feat(ui): table headers stand out — header band, hover highlight, right-aligned sort icon (#151)
- Issue #151 addressed on GitHub (branch `151-table-header`, on top of #153)
- `telepad-gui/src/table.rs` `title_line`: header band colour + line under it, sortable titles light up on hover
  (background and text), title cut with "…" left, sort caret right-aligned; `widgets.rs` `Palette::head`
  (`HeadColors`, dark and light); Hosts auto-fit always reserves the caret width (`overview.rs` `header_text`)
- Every table gets it through the #153 component (no per-view code)
- Verified: fmt, clippy, tests (new `table_header_colours_are_readable_and_stand_out`: WCAG contrast of header /
  hover text, band vs rows, both themes). Not verified on screen (session locked)

## [2026-11-25] — feat(ui): table framework — simple and paged tables, filter row, right-click menu, exports (#153)
- Issue #153 addressed on GitHub (branch `153-table-framework`)
- New: `telepad-gui/src/table.rs` (component: `show` / `controlled`, `Kind::Simple` / `Fill` / `Paged`, filter row
  above the titles, header sort, right-click = own items + Filter by / Clear All Filters / Export CSV, Excel, PDF /
  Copy as JSON), `telepad-app/src/grid.rs` (`TableState`, wtbapp filter rules with units, natural / unit sort,
  `TableMsg`), `telepad-core/src/table_export.rs` (CSV with BOM, JSON, `.xlsx`, PDF via `pdf-writer` 0.15.0 +
  `ttf-parser` 0.25.1 with embedded UI fonts, `.telepad-part` writes); `Effect::ExportTable` / `Effect::CopyText`,
  PDF above 5000 rows asks first
- Converted: Hosts (all host pages), Groups / Clusters, disks, network, ports, fans, temperatures, Docker containers
  (host page and Docker overview), Swarm / Kubernetes tables, file panes and History, database lists / structure
  columns / query results / Data grid (server sort and filter kept; CSV / Excel open the #139 Export dialog),
  Host Management, Authorized keys (by server / by key), My keys, Log info, Update Strategy hosts
- Not converted (forms / logs, not data tables): key-value grids (System, Usage, Maintenance, forms), structure
  editor, import mapping / preview, key run results, SQL log
- Verified: `cargo fmt --check`, `clippy -D warnings`, `cargo test --workspace` (new: 7 core export tests, 7 app
  behaviour tests, GUI PDF font test); sample PDF rendered with PyMuPDF (header, stripes, `→`, `°C`, copyable text).
  Not verified: the GUI on screen (Windows session locked, screenshots black) — tester checklist
- Docs: `docs/USER_MANUAL.md` (new "Tables" section, filter boxes above titles), AGENTS.md (modules, table rule)

## [2026-11-25] — feat(ui): table framework — simple and paged tables, sort and filter row everywhere, right-click menu with Filter by, Clear All Filters, export CSV / Excel / PDF, Copy as JSON
- Issue #153 created on GitHub
- Scope: telepad-gui (table component, every table view), telepad-app (table state, Msg / Effect), telepad-core (table export: CSV / xlsx / PDF / JSON), runtime
- Labels: enhancement
- Owner decision: new issue (not part of #151); sort + filter row on every table, simple and paged

## [2026-11-25] — feat(ui): pager footer — record info left, controls right, continuous mode toggle (wtbapp / Senar style)
- Issue #152 created on GitHub
- Scope: telepad-app (pager.rs, db.rs, logins.rs), telepad-gui (widgets::pager_bar, database / logins views)
- Labels: enhancement

## [2026-11-25] — feat(ui): shared table header component — header background, hover highlight, right-aligned sort icon
- Issue #151 created on GitHub
- Scope: telepad-gui (shared table header module, all TableBuilder / Grid tables)
- Labels: enhancement

## [2026-11-24] — Telepad 0.9.9
- **Groups and Clusters** (#144, #145): optional, independent labels for hosts. New Groups /
  Clusters pages (sidebar under My Computer) with a fixed Ungrouped / No cluster entry; add,
  rename, describe, reorder, delete; each opens a "Hosts - [name]" page (table / cards, Add hosts…).
  Set from the host menu, the editor or Host Management; cards show them; the Hosts page can list
  by group and show Group / Cluster columns. Kept in JSON / OpenSSH export (schema 5).
- **Hosts table** (#143): columns fit the page and follow every resize; Flags gets its room and
  the normal text size (icons only, never cut off, when a row's labels do not fit); dragged widths
  stay until double-click / Auto-fit (#150).
- **Hosts that drop ping** (#125): a TCP check of the SSH port tells up from down, so they are no
  longer held down for 10 minutes after one failed SSH attempt.

## [2026-11-24] — Tested and merged: #143, #144, #145 (PR #148)
- Windows 11, release build, copy of the inventory; CI green on Windows, macOS, Linux, `db-live`,
  `files-live`. Issues closed with test comments. Fixed while testing: set dialogs were drawn
  twice with Groups and Clusters both open (doubled typing).

## [2026-11-24] — fix(ui): flags are never cut off in the Hosts table (follow-up to #143)
- With Group / Cluster columns shown and the sidebar open, the Flags cell was cut (`EOL …`).
  Group / Cluster columns now give way with the long text columns (first), and a row whose flag
  labels still do not fit shows the coloured flag icons only, details on hover.
- Files: `gui/src/views/overview.rs` (+1 `fit_widths` test), `docs/USER_MANUAL.md`.
- Verified: fmt, clippy, tests; GUI on an inventory copy with Group + Cluster columns, sidebar open.

## [2026-11-24] — feat(hosts): host groups and clusters (#144, #145)
- Issues #144 and #145 addressed on GitHub (branch `144-host-groups-clusters`, one model for both).
- Core: `HostEntry::group` / `cluster`, `SetKind` / `HostSet` / `check_set_name`; OpenSSH tags
  `# telepad: group|cluster <name>`; `store` schema 5 (`hosts.grp` / `hosts.cluster`,
  `host_sets`), `sets` / `save_set` / `delete_set` / `order_sets` / `assign_set`; JSON export /
  import with `sets`; Host Management compares Group / Cluster.
- App: `sets.rs` (Groups / Clusters pages, "Hosts - [name]" pages restored with the workspace,
  add / edit / reorder / delete, Add hosts…, assign); a group change keeps the host's report.
- GUI: sidebar My Computer – Groups – Clusters – Hosts; `views/sets.rs`; host menu Group / Cluster
  submenus; editor Group / Cluster; cards show both; Hosts page By group / Group / Cluster columns.
- Verified: fmt, clippy, tests (core +2, app +7); GUI on an inventory copy: add / rename / page
  follows / Add hosts / right-click assign / By group / cluster page with Group column / restore.

## [2026-11-24] — fix(ui): Hosts table fills the page width, columns follow the page (#143)
- Issue #143 addressed on GitHub (branch `143-hosts-table-width`).
- `views/overview.rs`: `fit_widths` (content widths over every listed host, spare width to
  Description / OS / Flags / Docker, shrink order: long text, then bars, then Host / Flags /
  Updated), recomputed every frame so resizing the page re-flows the columns; a dragged column
  keeps its width (`Layout::manual`), double-click on its border or header ▸ Auto-fit columns
  makes it automatic again; a click on a border never sorts. Flag chips in the normal text size
  (`widgets::chip_text`), all flags on hover when cut.
- Verified: fmt, clippy, tests (gui +3 `fit_widths` tests); GUI on an inventory copy: maximized
  window, sidebar collapsed, drag / double-click a border, narrow 1400 px window (scrolls).

## [2026-11-24] — Tested and merged: #125 (PR #146)
- Windows 11, release build; fmt, clippy, tests green; CI green on Windows, macOS, Linux, `db-live`, `files-live`.
- `telepad-check` on a copy of the 56-host inventory: 8 failures. GUI on the same copy for ~5 min: 49 up / 7 down, all
  among the 8 (the 8th a one-off timeout on a host that answers ping); the ICMP-blocked host with SSH up stays up.
  Issue closed with the test summary.

## [2026-11-24] — fix(collector): hosts that drop ICMP ping are tried over SSH again next round (#125)
- Issue #125 addressed on GitHub (branch `125-ping-blocked-hosts`).
- `collector::reach`: ping, else a TCP connect to the SSH port (`Reach::Ping` / `Port` /
  `Silent` / `Indirect`); used after a failed SSH attempt and in the ping-first path, and
  in the ping round only for hosts that are down (`PingJob { host, port }`), so up hosts
  get no extra connections in their sshd log. `Outcome` / `Update::Done` carry `reach`
  instead of `no_ping`; `HostEntry::is_proxied`.
- App: `no_ping` (check before SSH) only for `Silent` hosts, or proxied hosts after two SSH
  failures in a row (`HostState::ssh_fails`); `port_open` shown on the host page and the
  Update Strategy list; a down host whose SSH port opens is read at once.
- Messages: *(no ping reply, SSH port 22 open / closed)*; skipped: *not reachable: no ping
  reply, SSH port 22 closed — SSH is tried again when the host answers ping or its SSH port
  opens*.
- Files: `core/src/collector.rs`, `core/src/config.rs`, `core/src/strategy.rs`,
  `app/src/{msg,lib,state,update}.rs`, tests (`tests_strategy.rs` +4), `gui/src/runtime.rs`,
  `gui/src/views/{detail,strategy}.rs`, `docs/USER_MANUAL.md`, `AGENTS.md`.
- Verified: fmt, clippy `-D warnings`, `cargo test --workspace` (core 223, app 185, gui 7).
  Not verified yet: GUI down count against `telepad-check` on the real inventory (tester).

## [2026-11-24] — Issues #143–#145 created (Hosts table width, host groups, clusters)
- #143 fix(ui): Hosts table fills the page width, auto-resizes columns, Flags not clipped and readable — labels: bug
- #144 feat(hosts): optional host groups — Groups page, Ungrouped, Hosts - [Group] page, group on cards — labels: enhancement
- #145 feat(hosts): user-defined clusters separate from groups — Clusters page, Hosts - [Cluster] page, cluster on cards — labels: enhancement
- Platform: GitHub; scope: telepad-core (store schema 5, config tags), telepad-app, telepad-gui

## [2026-11-24] — Telepad 0.9.8 released
- Tag `v0.9.8` (PR #142); release workflow green, 8 assets with `.sha256` published;
  `telepad-check --check-update` finds it.

## [2026-11-24] — Telepad 0.9.8
- **Database grid** (#138): a filter box under every column (contains, `=x`, `!x`, `>x`,
  `<x`, `NULL`, `!NULL`) together with a Custom WHERE; **Columns** chooser with search,
  kept per table; pager footer *Record [1 - 100] of 2 345* with first / previous / page /
  next / last and typed rows per page (100 by default).
- **Export / Import** (#139): CSV, SQL INSERTs or Excel (.xlsx) — filtered rows, whole
  table, this page or a query result; import CSV / Excel / SQL INSERTs with a column map
  and preview, in one transaction (the first error undoes everything).
- **Diff** (#135): git-style colours (`-` red deleted, `+` green added) and both sides
  scroll together.
- **Log info** (#140): the pager is a footer under the table with record info and
  first / previous / next / last.
- Fixes: Windows `My Documents` and other legacy junctions (#134) are hidden and open their
  real folder; an already open window comes back to the front from its button (#136);
  clicks anywhere in a table cell or header select / sort (#137).

## [2026-11-24] — Tested and merged: #134–#140 (PR #141)
- Full pass on Windows 11 (UI Automation walkthrough, live database tests); CI green on
  Windows, macOS, Linux, `db-live`, `files-live`, release builds. Issues closed by the PR;
  test summary commented on each.

## [2026-11-24] — Tested #134–#140 (stack ending at `139-db-export-import`)
- Windows 11, release build; fmt, clippy `-D warnings`, `cargo test --workspace` (core 219,
  app 181, gui 7); live database tests against throwaway MariaDB 11 / PostgreSQL 17
  containers on 127.0.0.1 (filter boxes, `COUNT(*)`, import incl. rollback) — removed after.
- GUI via UI Automation on a copy of the inventory: #134 legacy junctions hidden, `My
  Documents` opens `Documents`; #136 a minimized database window comes back when its
  button is clicked again; #137 sort from the empty part of headers (database grid, Hosts
  table), row select from empty cell space; #138 filter box `=Springfield` → 83 of 250,
  20 rows per page → 13 pages, last page `Record [241 - 250] of 250`, Columns chooser hides
  a column (kept); #139 CSV export of 250 rows / 4 shown columns in grid order, import of 3
  CSV rows with a column map (skip, NULL, `O'Brien`) → 253, re-import rolled back with
  "Row 1 of 3: Duplicate entry"; #135 Diff `-` red / `+` green with counts, synchronized
  scrolling to the matching line; #140 Log info footer `Record [941 - 955] of 955`, stays
  visible while rows scroll.
- Fixed during testing: the database window's status line said "via SSH" for this
  computer; live MySQL test cleaned its imported rows.
- Not verified: Excel / SQL export in the GUI (unit-tested round trip), PostgreSQL GUI
  import, Linux / macOS GUI (CI builds them).

## [2026-11-24] — #134–#140 implemented (stacked branches `134-…` → `136-…` → `137-…` → `140-…` → `138-…` → `135-…` → `139-…`)
- #134 fix(files): Windows legacy junctions — hidden / system taken from the link itself,
  a link opens at its target (`list_local_at`), plain "access denied" text. Files: core
  `files/mod.rs`, gui `runtime.rs`, app `tests_files.rs`, manual.
- #136 fix(ui): a message that leads to an open page (Edit, Open files, Open database, Log
  info, host page, Authorized keys, Host Management) restores and raises it (`update.rs`
  `raise_target` / `raise_win`). Files: app `update.rs`, `tests_workspace.rs`, manual.
- #137 fix(ui): `widgets::cell_text` / `cell_click`: whole cells and header cells take
  clicks (database grids, file panes, Log info, Hosts table); database grids centred.
- #140 feat(keys): `telepad-app::pager::Pager` + `widgets::pager_bar` (Record [a - b] of n,
  first / previous / Page [n] of N / next / last, typed rows per page, ask above 100); Log
  info's pager is a sticky footer.
- #138 feat(db): filter row under the Data grid headers (`sql::filter_condition`, quoted
  literals, wtbapp rules) with the Custom WHERE; Columns chooser (search, per table in
  `settings`); pager footer with `COUNT(*)` total; 100 rows by default.
- #135 feat(editor): git-style Diff (- red deleted left, + green added right, counts) and
  synchronized scrolling to the matching line (`compare::line_map`), Sync scroll toggle.
- #139 feat(db): Export (CSV / SQL / .xlsx; filtered rows, whole table or page; shown or all
  columns; query results too) and Import (CSV / Excel / SQL INSERTs; column map, preview,
  one transaction, error names the row; never on Read-only); new deps `csv` 1.4.0,
  `rust_xlsxwriter` 0.104.0, `calamine` 0.38.0.
- Verified: fmt, clippy `-D warnings`, `cargo test --workspace` (core 219, app 181, gui 7).
  Not verified yet: GUI (tester), live MySQL / PostgreSQL import (CI `db-live`).

## [2026-11-24] — Issues #134–#140 created on GitHub
- #134 fix(files): Windows legacy junctions (My Documents) — hide system folders, open the link target instead of Access denied (bug; core files, app files)
- #135 feat(editor): git-style Diff colours (+ green added, - red deleted) and synchronized scrolling (enhancement; core compare, gui text_editor)
- #136 fix(ui): opening an already open page restores and raises its window (minimized or behind) (bug; app workspace)
- #137 fix(ui): table cells and headers react to clicks anywhere in the cell — database grid select / centring, sort on header click (bug; gui database, files)
- #138 feat(db): data grid filter row, column chooser and pager footer (Senar / wtbapp style, 100 rows default) (enhancement; core db, app db, gui)
- #139 feat(db): export and import table data (SQL, CSV, Excel) (enhancement; core db, app db, gui)
- #140 feat(keys): Log info pager as a sticky footer with record info and first / previous / next / last (enhancement; gui logins, widgets)
- Reference for #138 / #140: wtbapp `code2/public/js/y.panel.js` (`pager_*`, `filter_build`), `y.app.js` (`y_record_info`, `y_page_size_ask`, `y_filter_match`), `y.select.js`; Senar.

## [2026-11-24] — Telepad 0.9.7
- **My Computer** (#129): a page above **Hosts** for the PC Telepad runs on, without SSH —
  System, Maintenance, Usage, Disks, Network, Sensors, Docker, Ports in use; **Open
  Terminal** (a local shell), **Open files…** with this computer on both sides, and its own
  MariaDB / MySQL / PostgreSQL opened directly on `127.0.0.1`. `telepad-check --local`.
- **File windows** (#130): a click anywhere on a row selects it (also the `..` row, the
  icon and the date), Shift+click selects a range, text is centred in the row.
- **Compare, Synchronize, Diff, Transfer settings** (#131): mark what differs between the
  two folders; make one folder match the other (or both ways) after a preview of every
  copy and delete; open a file of each pane side by side in the editor with the differing
  lines marked; per host Default / Text / Binary mode, new and updated files only, and
  excluded folders.

## [2026-11-24] — Tested and merged: #129, #130, #131 (PR #132)
- Full pass on Windows 11 (UI Automation walkthrough, headless `--local` and all hosts);
  CI green on Windows, macOS, Linux, `db-live`, `files-live`, release builds. Issues closed
  by the PR; test summary commented on each.

## [2026-11-24] — Tested #130, #129, #131 (branches `130-file-row-click` → `129-my-computer` → `131-files-compare-sync`)
- Windows 11, release build; fmt, clippy `-D warnings`, `cargo test --workspace` (core 213,
  app 171, gui 7). Headless: `telepad-check --local` (≈ 1.2–2 s; 52 containers = `docker ps -a`,
  disks / IPs / ports match), all 56 hosts read-only (49 ok, 7 unreachable or password-only as
  before — remote collection unchanged).
- GUI on a copy of the inventory via UI Automation + window captures: My Computer above Hosts;
  System / Maintenance / Usage / Disks / Network / Sensors (not available) / Docker sections;
  Open Terminal opened a local shell; Open files… = This computer on both sides; Open
  PostgreSQL :5432 connected straight to 127.0.0.1 (server's own auth error, no SSH); the
  layout (My Computer, local files, database, editor) came back after a restart.
  #130: clicks on the Modified cell and on empty cells of `..` select the row, text centred.
  #131: Compare marks (only here / newer / older / different / same), Hide identical,
  Transfer settings (exclude `node_modules` saved), Synchronize preview (3 copies, 2
  deletes) then run: disk matched the preview, History 2 entries; Diff side by side with
  marked lines, edit + Save of one side written.
- Fixed during testing: database window said "through the SSH login" for this computer;
  file hint said Upload / Download for two local folders; rows did not fill the pane without
  an Owner column; editor label case; `local::run` gated to Windows (Linux / macOS clippy).
- Noted: Default mode copies known text files with the target's line endings, so a mixed-
  ending `.conf` shows "different size" after a copy between two Windows folders.
- Not verified: Linux / macOS (CI builds them), MariaDB local connect (only PostgreSQL here).

## [2026-11-24] — feat(files): compare, synchronize, diff, transfer settings (#131)
- Issue #131 addressed on GitHub (branch `131-files-compare-sync`, on top of `129-my-computer`).
- **Compare** marks both panes (only here / newer / different size / same, 2 s slack),
  **Hide identical**. **Synchronize…**: left → right, right → left or both (newer wins),
  recursive, optional delete (off by default, never both ways); **Preview** lists every
  copy and delete, **Synchronize** runs one transfer each way + the deletes (history).
  **Diff** opens one file of each pane side by side in the editor with differing lines
  marked, each side saved on its own. **Transfer settings…** per host (`files_opts:<alias>`):
  Default / Text / Binary (CRLF on Windows, LF on hosts; NUL or > 64 MiB stay binary),
  new and updated files only (no question; rsync `--update`), excluded folders (globs;
  rsync `--exclude`).
- Files: core `files/compare.rs` (new), `files/transfer.rs`, `files/rsync.rs`,
  `files/live_tests.rs`, `store.rs`; app `files.rs`, `editor.rs`, `tests_files.rs`; gui
  `views/files.rs`, `views/text_editor.rs`, `runtime.rs`; `docs/USER_MANUAL.md`,
  `README.md`, `AGENTS.md`.
- Verified: fmt, clippy `-D warnings`, `cargo test --workspace` (core 213, app 171, gui 7).
  Not verified yet: GUI (tester).

## [2026-11-24] — feat(local): My Computer page (#129)
- Issue #129 addressed on GitHub (branch `129-my-computer`, on top of `130-file-row-click`).
- **My Computer** above **Hosts** in the sidebar (`Win::MyComputer`, layout key `local`): the
  host page of this PC without SSH — System, Maintenance (reboot pending), Usage, Disks,
  Network, Sensors ("not available" without admin on Windows), Docker, Ports in use. Read
  while the page is open (live interval, not while paused) and on Refresh.
- Windows: `sysinfo`, `netstat -ano`, `reg query`, `docker` / `podman` CLI; Linux / macOS:
  `script.sh` via local `sh -s`. Buttons: Open Terminal (local shell), Open files… (this
  computer on both sides), Open MariaDB / MySQL / PostgreSQL on 127.0.0.1 (owner decision:
  no SSH for this computer's databases). No Copy ssh / Edit / Clone / Delete.
- Transfers go through a `transfer::Remote` trait (`Sftp` or `ThisComputer`).
- `telepad-check --local [--json]`.
- Files: core `local.rs` (new), `config.rs`, `platform.rs`, `eol.rs`, `parse.rs`,
  `files/transfer.rs`, `db/client.rs`, `Cargo.toml` (`sysinfo` 0.40.4, Windows only); app
  `state.rs`, `msg.rs`, `update.rs`, `workspace.rs`, `files.rs`, `editor.rs`,
  `tests_local.rs` (new); gui `views/detail.rs`, `docker.rs`, `sensors.rs`, `files.rs`,
  `workspace.rs`, `mod.rs`, `runtime.rs`; check `main.rs`; `docs/USER_MANUAL.md`,
  `README.md`, `SECURITY.md`, `AGENTS.md`.
- Verified: fmt, clippy `-D warnings`, `cargo test --workspace` (core 208, app 167, gui 7);
  `telepad-check --local` on Windows 11 (≈ 2 s: OS, CPU, memory, disks, IPs, 50 containers,
  ports). Not verified yet: GUI page, Linux / macOS local read.

## [2026-11-24] — fix(files): whole file row selects on click (#130)
- Issue #130 addressed on GitHub (branch `130-file-row-click`).
- Every cell is plain non-selectable text; the row takes click, Ctrl / Shift+click,
  double-click, drag and right-click; the `..` row can be highlighted (never copied);
  cells centred vertically (`cell_layout`).
- Files: gui `views/files.rs`; app `files.rs` (`click_row`, `click_parent`,
  `clear_selection`), `tests_files.rs`; `docs/USER_MANUAL.md`.
- Verified: fmt, clippy, tests. Not verified yet: GUI clicks.

## [2026-11-24] — feat(files): compare directories, synchronize, diff between panes and transfer settings
- Issue #131 created on GitHub
- Scope: files (core `files/`, app `files.rs`, gui `views/files.rs`)
- Labels: enhancement

## [2026-11-24] — fix(files): whole file row (.. row, icon, Modified, Size cells) selects on click; centre text vertically
- Issue #130 created on GitHub
- Scope: gui `views/files.rs`
- Labels: bug

## [2026-11-24] — feat(local): My Computer page — monitor this PC like a host, terminal, files and local databases
- Issue #129 created on GitHub
- Scope: core (local collector, platform), app, gui
- Labels: enhancement

## [2026-11-24] — Telepad 0.9.6
- **Log info** (#126): a host's **Log info** button opens a page of who logged in over SSH,
  as which user, from where, how and with which key (the host's systemd journal, last 30
  days, read without sudo, only on open / Refresh). One table, newest first, with header
  sort, a filter per column, pages and typed rows per page; key names come from
  `authorized_keys`; this PC's (Telepad's) logins are hidden unless switched on.
- **Register Systemd Journal / Unregister**: a terminal that shows and runs
  `sudo usermod -aG systemd-journal <user>` / `sudo gpasswd -d <user> systemd-journal`
  after Enter (sudo asks for the password there). Works on Debian / Ubuntu and
  Fedora / RHEL / CentOS; hosts without systemd say so.
- Authorized keys: the key sshd actually accepted for Telepad is marked **last used by
  Telepad**; the lockout guard also covers login keys without a `.pub` file.
- `telepad-check --logins <alias>`.

## [2026-11-24] — Tested and merged: #126 (PR #127)
- Full pass on Windows 11 (UI Automation walkthrough, headless `--logins` on 49 hosts);
  CI green on Windows, macOS, Linux, `db-live`, `files-live`. Issue closed by the PR; test
  summary commented.

## [2026-11-24] — Tested #126 (branch `126-login-log`)
- Windows 11, release build; fmt, clippy `-D warnings`, `cargo test --workspace` (core 205,
  app 160, gui 7). Headless `telepad-check --logins` on all 49 reachable hosts: 33 readable
  (this read's key found on every one, counts match direct `journalctl` within new logins),
  14 denied (Register shown), RDP-only refused, no crash.
- GUI on a copy of the inventory via UI Automation: Log info button, page per host, restored
  with the workspace after restart, newest first, header sort, filters (`10.212`,
  `!<address>`, `>2026-11-24`), pages, typed rows per page (50 + Enter), this PC's logins
  toggle, key names, **last used by Telepad** on Authorized keys. Register on a denied host
  opened the terminal with the exact script; closed before Enter, host unchanged (`id -nG`).
- Fixed during testing: 30-day read took 80–145 s on a public host (≈ 870 000 sshd lines a
  month) and hit the 40 s timeout → own 3 min read timeout; Key name / Telepad columns were
  off-screen → fingerprint last + horizontal scroll; real fingerprints in test data replaced.
- Not verified: Fedora / RHEL host (none in the inventory), Unregister run to the end
  (would change a host), macOS / Linux GUI (CI builds them).

## [2026-11-24] — feat(keys): Log info page — SSH logins from the journal (#126)
- Issue #126 addressed on GitHub (branch `126-login-log`).
- **Log info** button in the host header (SSH hosts, after the database buttons) opens a
  page per host (restored with the workspace as `logins:<alias>`): `Accepted …` lines of
  sshd from the last 30 days (`journalctl -t sshd -t sshd-session`, no sudo, newest 5 000),
  flat table with header sort (asc → desc → newest first), per-column filters (wtbapp
  rules), pages with typed rows per page (20), key names from `authorized_keys` / this PC's
  keys, this PC's logins hidden by default. The key sshd accepted for the read (journal
  pid = this session's ancestor) is shown and marked **last used by Telepad** on Authorized keys.
- **Register Systemd Journal / Unregister**: terminal with `sudo usermod -aG systemd-journal "$U"`
  / `sudo gpasswd -d "$U" systemd-journal`, run after Enter (sudo asks). Access check is
  "journal readable" (also `adm` / `wheel` / root); no systemd → "not available".
- `login_keys` reads the public key from the private key when no `.pub` exists (lockout
  guard covers it). `telepad-check --logins <alias>`.
- Files: core `login_log.rs` (new), `authorized_keys.rs`, `collector.rs`, `lib.rs`; app
  `logins.rs`, `tests_logins.rs` (new), `state.rs`, `msg.rs`, `update.rs`, `workspace.rs`;
  gui `views/logins.rs` (new), `detail.rs`, `keys.rs`, `mod.rs`, `workspace.rs`, `runtime.rs`;
  check `main.rs`; `docs/USER_MANUAL.md`, `README.md`, `SECURITY.md`, `AGENTS.md`.
- Verified: fmt, clippy `-D warnings`, `cargo test --workspace` (core 205, app 160, gui 7);
  `telepad-check --logins` on `mattermost` (Debian 13, `systemd-journal`) and `dockerho`
  (Ubuntu, reads via `adm`): logins and this session's key found. Not verified yet: GUI
  (tester), Register / Unregister terminal on a host, Fedora / RHEL host (none at hand).

## [2026-11-24] — feat(keys): Log info page — SSH logins from the systemd journal per host, Register / Unregister journal access
- Issue #126 created on GitHub
- Scope: telepad-core (login_log, authorized_keys), telepad-app, telepad-gui, docs
- Labels: enhancement

## [2026-11-23] — fix(collector): hosts that drop ICMP ping stay down until the SSH retry after one failed SSH attempt
- Issue #125 created on GitHub
- Scope: collector (telepad-core `collector.rs`), telepad-app (`scope_at`, `collected` / `pinged`)
- Labels: bug
- Related to: #122, #36

## [2026-11-23] — Telepad 0.9.5
- **Update Strategy** (#122, ☰ ▸ Update Strategy…): Pause all, or pause single hosts (page,
  host page, right-click menu); per check on / off and interval — ping 30 s, live metrics
  1 min, network & updates 6 h, system info 1 day, SSH retry 10 min by default; replaces
  "Auto every 60 s" in the top bar. Saved in the new `update.db` next to `telepad.db`.
- **Ping check**: hosts are pinged on their own timer (no SSH); a host that answered and
  misses two pings is shown down at once and read again as soon as it answers.
- **Last known info**: OS / CPU info, addresses, ports and pending updates are kept in
  `update.db`, shown at once after a restart and not read again before they are due.
  Still read-only: Telepad never runs `apt-get update`.

## [2026-11-23] — Tested and merged: #122 (PR #123)
- Full pass on Windows 11 (UI Automation walkthrough, runtime checks against `update.db`,
  headless `dockerho`); right-click menu item confirmed by the owner. CI green on Windows,
  macOS, Linux, `db-live`, `files-live`. Issue closed by the PR; test summary commented.

## [2026-11-23] — Tested #122 (branch `122-update-strategy`)
- Windows 11, release build, copy of the real inventory (56 hosts), headless `dockerho`
  (OS, kernel, cores, disk, 25 containers, 41 ports match direct read-only commands).
- GUI driven by Windows UI Automation (egui AccessKit) + window-only capture (PrintWindow):
  no Pause in the top bar; status bar *1 host paused* opens Update Strategy; Pause all →
  *Paused … — nothing runs by itself*, no refresh for 75 s; Resume → read at once; paused
  host row *paused · last known: …*; row Resume reads it; filter + Pause / Resume N listed;
  Ping 5 s refused (*Ping: every 10 s to 1 h*), 20 s saved to `update.db`; Live metrics off
  stops live rounds while ping rounds go on; Reset to defaults saved; restart keeps Pause
  all and reopens the page; host page Pause / Resume updates writes `paused_hosts`;
  900 px wide stays usable.
- Runtime: paused host not collected while others are; Pause all survives restart;
  saved facts not re-read after restart.
- Fixed during testing: paused host showed *queued*; plural pause message.
- Not automated: the right-click menu item (posted clicks do not open egui context menus).
- Seen, not from #122: a host without ping reply that fails SSH once at start waits for the
  SSH retry (10 min) before it is tried again (#36 behaviour).

## [2026-11-23] — feat(collector): Update Strategy page, pause, ping check, last facts in update.db (#122)
- Issue #122 addressed on GitHub (branch `122-update-strategy`)
- Core: new `strategy.rs` (`update.db`: `strategy` + `last_facts`, `Strategy` / `Every` / `Check`
  limits, `StaticFacts` / `SlowFacts` shared with `collector::Scope::carry_over`); collector
  constants `STATIC_EVERY` / `SLOW_EVERY` / `DOWN_SSH_RETRY` replaced by the strategy;
  `NetAddr` / `Listener` / `Maintenance` deserialize.
- App: `Msg::SetPaused` / `StrategyOpen` / `StrategySave` / `StrategyReset` / `Pinged`,
  `Effect::SaveStrategy` / `SaveFacts` / `PruneFacts` / `Ping`; `Win::Strategy`; `HostState`
  `Seen` times (saved facts older than this boot), `known` facts, ping result / misses;
  `tests_strategy.rs` (8 tests).
- GUI: "Auto every 60 s" removed from the top bar; ☰ ▸ Update Strategy… page manages
  refresh: Pause all, intervals, host list with per-host Pause / Resume and Refresh
  (owner request 2026-11-23: pause by host, refresh settings on a page); host page and
  right-click menu Pause updates; status bar "Paused" / "N hosts paused" opens the page;
  `update.db` writer thread (`paused_hosts` table), ping rounds, `--update-db`;
  last known OS in the Hosts table and host page.
- Docs: USER_MANUAL (Refreshing, Update Strategy, files, command line), README, AGENTS.md,
  `.gitignore`.
- Verified: fmt, clippy `-D warnings`, `cargo test --workspace` (core 197, app 149, gui 7
  incl. glyph test); release GUI on a copy of the real inventory (56 hosts): `update.db`
  created, static + slow facts saved for 48 reachable hosts; after a restart no static / slow
  tier was read again (no newer `collected_at`). Not verified: the Pause button and the
  Update Strategy page by clicking (no desktop automation), ping marking a host down live.

## [2026-11-23] — feat(collector): Update Strategy page — pause, per-tier intervals, ping check, last facts kept in update.db
- Issue #122 created on GitHub
- Scope: collector (telepad-core `collector.rs`, new `update.db`), telepad-app, telepad-gui (top bar, ☰ menu, new page)
- Labels: enhancement
- Builds on #36 (tiered collection): intervals become settings, tier facts persist across restarts, Pause replaces "Auto every 60 s"

## [2026-11-22] — Telepad 0.9.4
- **OpenPGP** in My keys (#107): Ed25519 / RSA keys export as OpenPGP (GPG) with a User
  ID and optional passphrase; OpenPGP secret keys import to OpenSSH (checked with GnuPG).
- **Remote Desktop password in Windows Credential Manager** (#108): saved as
  `TERMSRV/<address>` like Remote Desktop's *Remember me*; Forget; never stored by Telepad.
- **Remote Desktop: Scale to the window** (#120): `smart sizing` keeps the desktop size
  (e.g. 1920 × 1080) instead of being read as *Fit the window*.
- Hardening from the 0.9.3 review: database files readable by the owner only on macOS /
  Linux (#110); history CSV export defuses formula cells (#111); generated / converted keys
  narrowed before the move, by SID, a permission problem is a warning (#112).

## [2026-11-22] — Fixed and merged: #107, #108, #110, #111, #112 (PRs #114–#118)
- #111 history CSV export defuses formula cells; #110 Telepad's databases mode 600 on
  macOS / Linux (note when not possible); #112 keys narrowed before the move, by SID,
  failure as a warning; #108 RDP password in Windows Credential Manager (TERMSRV, Win32
  API via `windows-sys`, never read back); #107 OpenPGP export / import (rPGP; checked
  with GnuPG 2.4.7: import, same SSH key, signing).
- CI green on Windows, macOS, Linux, `db-live`, `files-live`, package builds.
- GUI on Windows 11 (lab, fake home): OpenPGP convert with User ID; Credential Manager save
  → `cmdkey` shows the Domain Password → Forget removes it.
- Not verified: an mstsc login with the saved credential (no Windows RDP host in the lab).
- Not released yet (main is ahead of v0.9.3).

## [2026-11-22] — Post-release review of v0.9.3 (#99–#102)
- Reviewed merges 11c452d, cec833e, fcff314, 35557a9 and release 377fca8 on `main`.
- No telemetry: the only HTTP client is the update check (GitHub, `telepad/<version>`
  user agent); other connections are TCP probes to the user's own hosts and the local
  SSH tunnel. No `unsafe`, no new shell strings (arguments passed separately), no secrets
  or key material in the tree (only PEM headers in tests), monitoring stays read-only.
- Issues filed: #110 (database files `0644` on macOS / Linux), #111 (CSV formula
  injection in history export), #112 (generated key ACL step after the move).

## [2026-11-22] — Telepad 0.9.3
- **Workspaces** (#99): file windows (folders), editor windows (paths, never text) and
  database windows (connection, database / schema) come back with their workspace and on
  start; databases reconnect with the saved password. Leaving a workspace or closing
  Telepad shows one modal listing what would be lost (unsaved editor text, grid edits,
  structure changes, query text, Host Management / Authorized keys work, open dialogs):
  **Yes** / **Back**. Running uploads and downloads keep going in the background.
- **History** (#100): `history.db` (90 days): the file window's History tab (transfers,
  file operations, editor saves) and the database window's SQL log (HeidiSQL style,
  passwords masked); export CSV, clear.
- **My keys** (#101): the key pairs on this computer, Generate (ssh-keygen, Ed25519),
  Convert / export / import between OpenSSH, PuTTY PPK v2 / v3, PEM, PKCS#8, DER, PKCS#12,
  JWK and public-only forms (PPK checked against puttygen 0.83).
- **Remote Desktop settings** (#102) per host in `telepad.db`, Import / Export `.rdp`,
  Open RDP with a temporary `.rdp` (mstsc / Windows App) or `xfreerdp` arguments.
- Fixes: RDP-only hosts imported without a Port line get 3389.
- README and manual: how Telepad works (diagrams), annotated screenshots.

## [2026-11-22] — Tested and merged: #99, #100, #101, #102 (PRs #103–#106)
- Stacked branches; CI green on Windows, macOS, Linux, `db-live`, `files-live` (and the
  package builds); issues closed with test notes.
- GUI tested on Windows 11 with lab containers (made-up hosts, documentation addresses,
  MariaDB next to one host) and a fake home folder (no real keys or paths in
  screenshots): leave modal (Back / Yes / Escape / quit), 2.3 GB upload kept in the
  background, windows back after switch and restart, SQL log and history read back,
  generate + convert to PPK v3, RDP settings + Open RDP (.rdp checked, mstsc closed).
- Fixed during the test: doubled transfer titles, "just now" → "this session", leave
  question made modal, My keys detail width, mstsc drive list, RDP-only import port.
- Follow-ups filed: #107 (OpenPGP), #108 (Windows Credential Manager for RDP).

## [2026-11-22] — feat(rdp): saved Remote Desktop settings per host, open with a generated .rdp, import / export .rdp
- Issue #102 created on GitHub
- Scope: telepad-core (store, rdp, platform), telepad-app (host editor), telepad-gui
- Labels: enhancement (windows, macos, linux)

## [2026-11-22] — feat(keys): My keys tab — list local keys, generate key pairs, convert between OpenSSH, PuTTY and other formats
- Issue #101 created on GitHub
- Scope: telepad-core (local_keys, platform), telepad-app (keys), telepad-gui (Authorized keys page)
- Labels: enhancement (windows, macos, linux)

## [2026-11-22] — feat(history): log file transfers and database commits (HeidiSQL-style SQL log)
- Issue #100 created on GitHub
- Scope: telepad-core (history store), telepad-app (files, db), telepad-gui (log panels)
- Labels: enhancement (windows, macos, linux)

## [2026-11-22] — feat(ui): workspaces reopen file, database and editor windows; reset unsaved settings on leave, transfers keep running
- Updated: leave question (Save all / Discard / Cancel) for unsaved, uncommitted or running work
- Updated: unapplied Host Management and Authorized keys changes discarded, both pages reset on leave
- Updated: leaving always discards and resets unsaved / uncommitted / unapplied work (settings too, so the same config is not edited twice); one modal lists it, Yes switches, Back stays in the previous workspace (Save all dropped)
- Updated: file transfers are not cancelled on leave; they keep running in the background and show in the same host's File window in the new workspace; only settings and opened files are reset
- Issue #99 created on GitHub
- Scope: telepad-app (workspace), telepad-core (prefs), telepad-gui (runtime)
- Labels: enhancement (windows, macos, linux)

## [2026-11-21] — Telepad 0.9.2
- **Window picker** (#92): the top bar shows the window in front and how many are open;
  click it to search every open window (minimized ones too) and bring one to the front.
  The sidebar's *Open windows* list is gone. **Theme** moved to **☰ → Settings**.
- **Host Management** (#93): **Add host…**, **Import** (file, `~/.ssh/config`, pasted text)
  and **Export…** are on its Telepad side; the ☰ menu keeps only Settings and Software
  update (Host Management and Authorized keys open from the sidebar).
- **Workspaces** (#94, WinBox style): `<none>` / `<own>` / your own, searchable dropdown
  with a delete icon per workspace and Save / Add… at its foot; switching closes the
  windows and opens the picked set (host windows by alias); saved automatically in the new
  `preference.db` next to `telepad.db` (`--prefs` / `TELEPAD_PREFS`); the old layout
  becomes `<own>` on the first start. **Arrange**: Tile, Stack, Minimize all, Restore all;
  title bars use corners-out / corners-in for maximize / restore.
- README: top bar section and new screenshots.

## [2026-11-21] — Tested and merged: #92, #93, #94 (PRs #95–#97)
- Branches stacked (#92 → #93 → #94); each merged after CI green on Windows, macOS, Linux,
  `db-live`, `files-live`; issues closed with the test notes.
- GUI tested on Windows 11 in a throwaway workspace (made-up hosts, documentation
  addresses), the window driven by a scratch PowerShell helper and captured window-only
  (desktop automation tools were not available): picker search / Enter / Escape, ☰ Settings,
  Add host / Import on Host Management, add / switch / `<none>` / delete workspaces, Tile,
  Stack, Minimize / Restore all, maximize icons, restart keeps the workspace.
- Found and fixed during the test: dropdowns opened with the first row highlighted, so Enter
  picked `<none>`; they now open on the current entry. Owner follow-up: Host Management left
  the ☰ menu too.
- Not covered by the GUI pass: the unsaved-editor stop on switch and an unreadable
  `preference.db` (unit tests); Export (native save dialog).
- README screenshots retaken from local lab containers (1000 × 480; host window left out).

## [2026-11-21] — feat(ui): named workspaces (WinBox style) saved in preference.db, window arrange (tile, stack, minimize all)
- Issue #94 created on GitHub
- Scope: core (new preference.db) / app (workspaces, arrange) / gui (top bar dropdown, Arrange menu, title-bar icons)
- Labels: enhancement

## [2026-11-21] — feat(ui): add / import / export hosts on the Host Management page, slimmer ☰ menu
- Issue #93 created on GitHub
- Scope: gui (Host Management page toolbar, ☰ menu)
- Labels: enhancement

## [2026-11-21] — feat(ui): searchable open-windows picker in the top bar, Theme moves to ☰ Settings
- Issue #92 created on GitHub
- Scope: gui (top bar, workspace sidebar, ☰ menu) / app (workspace filter)
- Labels: enhancement

## [2026-11-20] — Telepad 0.9.1
- **Hosts page** (#83): the table fills the window; double-click a column border to fit it;
  rows highlight on hover; click a row to open the host, **right-click** for its menu (Open
  SSH, Files, databases, Edit, Clone, Delete); search moved into the page; "Overview — all
  hosts" is now **Hosts**; the folded sidebar centres its icons.
- **Docker / Podman**, **Kubernetes** and **Docker Swarm** pages (#84).
- **Authorized keys** (#85): groups from the `#` comment lines, add a key into a group,
  **Edit file** opens `authorized_keys` in the editor.
- **Light theme** (#86): grey background, white bordered windows, visible buttons and inputs.
- README: screenshots and a "Using Telepad" section.

## [2026-11-20] — Tested and merged: #86, #83, #84, #85 (PRs #87–#90)
- All four merged after CI green on Windows, macOS, Linux; issues closed. Owner follow-ups
  during the work: SSH / Files buttons became icons, then a right-click host menu (with
  databases); the host name in the table is plain text so the menu works on it too.
- README screenshots taken from a throwaway workspace (made-up host names, documentation
  addresses, local lab containers), cropped without the status bar; the host window shot was
  left out because it shows this PC's hardware.

## [2026-11-20] — feat(keys): key groups, add into a group, edit the file (#85)
- Issue #85 addressed on GitHub (branch `85-key-groups`, on top of #84).
- Core: `AuthKey::group` from the `#` line above (blank lines ignored, last comment line of a
  block names it, none = No group); add script inserts via awk (`INSERT_AWK`, key and group
  passed in the environment from quoted here-documents): end of the group's block, or a new
  `# group` block at the end, or — no group — before the first comment line; `check_group`;
  `apply` / `apply_all` / `script` take the group. Tests: parsing groups, adding into a
  group / a new group / no group with the local `sh`.
- App: `KeysDraft::group`, `KeyHolders::groups`, `key_groups`; `Effect::ApplyKey { group }`;
  `FmMsg::OpenFile` + `FileSession::pending_edit` + `EdMsg::OpenPath` (opens
  `~/.ssh/authorized_keys` once the file window is connected); the list is read again after
  saving that file. Tests.
- GUI: group headings (By server), groups per key (By public key), Group field with existing
  groups (Add / revoke), yellow **Edit file** button; editor warning bar for authorized_keys.
- Docs: USER_MANUAL (groups, Edit file, Group field), AGENTS.
- Verified on Windows 11 (lab containers): Edit file connects and opens the file with the
  warning (nothing saved); fmt, clippy, tests (95 app; core group tests run with Git Bash `sh`).

## [2026-11-20] — feat(docker): Docker / Podman name, Kubernetes and Docker Swarm pages (#84)
- Issue #84 addressed on GitHub (branch `84-clusters`, on top of #83).
- App: `Win::Kube` / `Win::Swarm` (layout keys `kube`, `swarm`), `table::cluster_rows` +
  `ClusterKind` / `ClusterRow` (one row per cluster id, several managers → one cluster, Swarm
  workers skipped); test.
- GUI: `cluster::cluster_page` (hosts it was reached from, problems, the existing Swarm /
  Kubernetes panels with their confirmed actions; empty note when none — owner: buttons are
  always shown); sidebar **Docker / Podman**, **Kubernetes**, **Docker Swarm**; Docker page
  marks Podman hosts.
- Also (#83 follow-up, owner idea): the SSH / Files icon buttons became a **right-click host
  menu** on table rows and cards: Open SSH / RDP (amber), Files (yellow), detected databases
  (host and containers), Open host window, Edit, Clone, Delete…. Table labels are no longer
  selectable, otherwise each label took the row's clicks and hover (found with egui's
  interaction snapshot).
- Docs: USER_MANUAL (Kubernetes and Docker Swarm, Docker / Podman, host menu).
- Verified on Windows 11 (throwaway workspace, lab containers): right-click menu → Files opens
  the file window, row highlight, Kubernetes page empty note, Docker / Podman page; fmt,
  clippy, tests (93 app). Not verified here: a real Kubernetes / Swarm cluster (none in the
  lab; grouping covered by the test).

## [2026-11-20] — feat(ui): Hosts page polish (#83)
- Issue #83 addressed on GitHub (branch `83-hosts-page`).
- Hosts table: the last column (icon buttons) is a remainder column, so the table fills the
  window; double-click a header border fits that column to its longest value (Excel style).
  egui_extras' own double-click auto-size never fires when the table has an id (it reads
  the double-click from another id), and clipped cells report their column width, so Telepad
  detects the double-click on the border itself (column left edges, the header responses are
  wider than their columns), clipped cells report their text's natural width, and the table is
  rebuilt with the fitted width. Rows highlight on hover and open the host on click; sortable
  headers show a hand cursor.
- Row buttons (table, cards), icon only per owner request: amber SSH / RDP (`Act::Caution`,
  own shades per theme, contrast test) and yellow Files (opens the host's file window); the host
  window's Open SSH / Open files… use the same colours.
- "Overview — all hosts" is now **Hosts** (sidebar, window title; layout key unchanged); the
  search box moved from the top bar into the Hosts and Docker page headers; Files and Databases
  left the sidebar; the folded sidebar centres its icons.
- Docs: USER_MANUAL (layout wireframe, Hosts table, button colours).
- Verified on Windows 11 (throwaway workspace, lab containers, light theme): table fills the
  window, double-click fit of the OS column, row click, icon buttons, folded sidebar; fmt,
  clippy, tests.

## [2026-11-20] — fix(ui): light theme too light (#86)
- Issue #86 addressed on GitHub (branch `86-light-theme`).
- Cause: egui's light visuals put panels and windows on the same gray 248 and buttons on
  gray 230 without a border, so windows, buttons and the background did not stand apart.
- Fix: `widgets::light_visuals()` (set with `set_visuals_of(Theme::Light, …)` at start):
  panel / workspace #e6e9ef, windows white with a #aeb6c2 border and a stronger shadow,
  buttons #e2e6ec with a #a9b2bf border (hover / pressed darker), inputs white with a border,
  faint rows #f1f3f6. Contrast tests run on the new panel and window colours, plus a test that
  the layers stand apart. Dark theme unchanged.
- Verified on Windows 11 (throwaway workspace, light theme): sidebar, Overview and Authorized
  keys windows; fmt, clippy, tests.

## [2026-11-20] — fix(ui): light theme too light — clearer backgrounds, window borders and buttons
- Issue #86 created on GitHub (user findings on 0.9.0)
- Scope: gui (theme visuals, widgets palette, workspace frames)
- Labels: bug

## [2026-11-20] — feat(keys): key groups from authorized_keys comments, add into a group, edit the file in the editor
- Issue #85 created on GitHub (user findings on 0.9.0)
- Scope: core (authorized_keys parser, add script) / app / gui (keys)
- Labels: enhancement

## [2026-11-20] — feat(docker): Docker / Podman page name and Kubernetes / Docker Swarm pages
- Issue #84 created on GitHub (user findings on 0.9.0)
- Scope: gui (docker_overview, new cluster pages) / app (workspace, table)
- Labels: enhancement

## [2026-11-20] — feat(ui): Hosts page polish — full-width table, auto-fit columns, search in page, hover, SSH / Files buttons, sidebar cleanup
- Issue #83 created on GitHub (user findings on 0.9.0)
- Scope: gui (overview, cards, workspace sidebar, panels, widgets) / app
- Labels: enhancement

## [2026-11-20] — Telepad 0.9.0
- New: **one window, WinBox style** (#77) — a page sidebar on the left (Overview — all
  hosts, Overview — Docker, Authorized keys, Host Management, Files, Databases; folds to
  icons) and pages as windows inside Telepad that move, resize, minimize, maximize and
  group as tabs. The host list is gone (hosts are in the overview); files, databases and
  the editor no longer open separate windows; the layout is remembered.
- New: **Authorized keys** page (#78) — the keys in each host's `~/.ssh/authorized_keys`,
  by server or by public key, with Revoke and Add shortcuts (still confirmed by typing
  `revoke` / `add`; Telepad's own login key is never revoked).
- Changed: **button colours** (#76) — red for delete / revoke / drop, yellow for edit,
  green for add, with separate shades for the dark and light themes.

## [2026-11-20] — Tested and merged: Authorized keys page (#78)
- PR #81 merged (CI green on Windows, macOS, Linux, `db-live`, `files-live`); issue closed.
- Tested on Windows 11 against the lab containers (see the #78 entry).

## [2026-11-20] — feat(keys): Authorized keys page (#78)
- Issue #78 addressed on GitHub (branch `78-authorized-keys`).
- Core: `authorized_keys::list_script` (read-only `cat` of `~/.ssh/authorized_keys` between
  markers), `parse_list`, `parse_authorized_keys` (options with quoted spaces, comments,
  blank / `#` lines, older types listed as not managed, other lines counted), `list` (adds
  the fingerprints Telepad logs in with), `list_all`; tests incl. "the list script only reads".
- App: `Model::auth_keys` (`AkHost` Loading / Ready / Failed per alias), `key_holders`
  (grouped by fingerprint), `KeysDraft` tab / server / open key / list filter; `AkLoad`,
  `AkListed`, `AkTab`, `AkPrepare` (shortcuts fill key + hosts and ask for the word);
  `Effect::ListKeys`; lists read on open, after hosts load when the page was reopened from
  the saved layout, and for the changed hosts when a run finishes; 4 tests.
- GUI: the page (By server / By public key / Add / revoke, Refresh), red Revoke (disabled
  for Telepad's login key and unmanaged types), green Add key / Add to server…, Revoke on all
  N servers; renamed Public keys → Authorized keys in the sidebar, window title and ☰ menu.
- Docs: USER_MANUAL (Authorized keys section), README, SECURITY, AGENTS.
- Verified on Windows 11 against the lab containers (throwaway workspace `fmws`): lists
  read, lab login key marked and not revocable, Add key from By server with the made-up
  alice@example.com key on both containers (added), By public key shows it on 2 servers,
  Revoke on all 2 servers with `revoke` (removed, lists back to one key each); your
  clipboard saved and restored around the paste; fmt, clippy, tests.

## [2026-11-20] — Tested and merged: #76 (PR #79) and #77 (PR #80)
- Both merged after CI green on Windows, macOS, Linux; issues closed. See their entries.

## [2026-11-20] — feat(ui): WinBox-style single window (#77)
- Issue #77 addressed on GitHub (branch `77-workspace`).
- App: `workspace.rs` — `Win` (Overview, Docker, Host, HostSync, Keys, Files(id), Db(id),
  Editor(id)), `Group` (inner window: tabs, active, rect, minimized, maximized, raise),
  `Workspace` (`open`, `close`, `sync` = session windows follow their session, `update(WsMsg)`:
  Open / Close / Focus / Minimize / ToggleMaximize / ActivateTab / Merge / Detach / Geometry /
  SetSidebarCollapsed, `save` / `restore`); `Msg::Ws`; `Model::ws`; `Select` opens the host
  window, `ShowOverview` opens Overview / Docker; the layout is saved with the view settings
  when it changes (`UiPrefs` + `sidebar_collapsed`, `workspace`; settings `ui_sidebar_collapsed`,
  `ui_workspace`). Overview, Docker, Host Management and Public keys reopen on start; host,
  files, database and editor windows do not (sessions). First start: Overview maximized.
- GUI: `views/workspace.rs` — page sidebar (Overview — all hosts, Overview — Docker, Public
  keys, Host Management, Files → host menu, Databases → open connections; open-window list;
  fold to icons), inner windows as framed areas clipped to the workspace (title bar drag,
  right / bottom / corner resize, minimize strip, maximize / double-click, close, tab menu
  "Show as a tab in" / "Own window", middle-click closes a tab), keys only in the front window.
  The host list is gone. Files, databases and the editor are no longer OS windows
  (`show_viewport_immediate` removed); Host Management and Public keys are pages; their
  dialogs stay over the workspace. Closing Telepad with unsaved editor tabs still asks.
  Coloured action buttons no longer use a child Ui (a wrapping row now wraps them); file
  panes clip to their half; the transfer queue keeps ≤ 40 % of a small window.
- Icons: `X`, `SQUARE`, `SIDEBAR`, `APP_WINDOW` (glyph test list).
- Docs: USER_MANUAL (Window layout with wireframe, windows inside Telepad, Hosts section
  replaces Host list), README, AGENTS.
- Verified on Windows 11 (throwaway workspaces `hm/ws` and `fmws`, lab containers
  `telepad-fm-sftp`): sidebar pages, host window from the overview, drag, minimize / restore,
  maximize, Docker merged as a tab into Overview, Host Management page (toolbar wraps),
  layout restored after restart, Files window with both panes, editor window from a
  double-click and its unsaved question (Don't save; file unchanged), folded sidebar,
  Public keys page; fmt, clippy, tests (8 new workspace tests). Not verified here: a
  database window (no database lab running; same code path as the others), macOS / Linux.

## [2026-11-20] — feat(ui): colour action buttons by risk — red delete / revoke, yellow edit, green add (#76)
- Issue #76 addressed on GitHub (branch `76-button-colours`).
- `widgets.rs`: `Act` (Danger / Edit / Add), `act_button` / `act_small` (filled, hover and
  pressed shades, faded when disabled, text kept on one line), `act_text` for menus; per-theme
  `Palette::act` (dark: deep maroon / amber / green with light text; light: clear red,
  yellow with dark text, green). Test: text contrast ≥ 4.5:1 on rest, hover and pressed
  fills in both themes, and different fills per theme.
- Applied in Host Management (Add to Telepad / config, delete in Telepad / config, row edit
  and delete), Public keys (Add key green + plus, Revoke key red + trash), host detail Edit /
  Delete, host editor Delete, delete confirmation, host list menu, file window toolbar / menu
  (new = green, edit / rename = yellow, delete = red), delete / overwrite buttons, editor
  Overwrite / Don't save, database (New table, Add column / index / foreign key, Insert row =
  green; Edit structure, Rename, cell Edit = yellow; Drop, Delete row, Forget, remove buttons,
  Run of a dangerous statement = red), Docker Remove, Swarm Remove stack.
- USER_MANUAL: button colours under Window layout.
- Verified on Windows 11 (throwaway workspace `hm/ws`): host detail, Host Management and
  Public keys in dark and light theme; fmt, clippy, tests. Note: Host Management's window
  grows to fit its toolbar now that button text no longer wraps; #77 makes it a resizable
  inner window.

## [2026-11-20] — feat(keys): Authorized keys page — list keys by server and by public key, add / revoke
- Issue #78 created on GitHub (depends on #77)
- Scope: core (`authorized_keys.rs` read-only list + parser) / app / gui (`views/keys.rs` as a page)
- Labels: enhancement

## [2026-11-20] — feat(ui): WinBox-style single window — page sidebar, inner windows (move, resize, minimize, maximize, tabs), in-window dialogs
- Issue #77 created on GitHub; refined the same day to the MikroTik WinBox style (inner windows: move, resize, minimize, maximize, tabs; ☰ top right for settings)
- Scope: app (`Page` navigation) / gui (sidebar, pages; Host Management, Files, Databases, editor no longer native windows)
- Labels: enhancement

## [2026-11-20] — feat(ui): colour action buttons by risk — red delete / revoke, yellow edit, green add
- Issue #76 created on GitHub
- Scope: gui (`widgets.rs` shared button helper; host_sync, keys, files, database, detail, … views)
- Labels: enhancement

## [2026-11-20] — Telepad 0.8.5
- Fixed: copy and paste (Ctrl+C / Ctrl+X / Ctrl+V, Cmd on macOS) now work with the system
  clipboard in every text field — for example pasting a public key into Public keys…
  (#71).

## [2026-11-20] — Tested and merged: copy and paste in text fields (#71)
- PR #74 merged (CI green on Windows, macOS, Linux builds and checks, `db-live`,
  `files-live`); issue closed.
- Tested on Windows 11 with made-up clipboard text (the user's clipboard restored): paste
  into Public keys, copy back out, same in the file window.

## [2026-11-20] — fix(ui): copy and paste do not reach the system clipboard in text fields (#71)
- Issue #71 addressed on GitHub (branch `71-clipboard`).
- Cause: the workspace built `eframe` with `default-features = false` and without its
  `clipboard` feature, so egui text fields never read or wrote the OS clipboard (the reason
  #42 has its own "Paste from clipboard" button).
- Fix: `clipboard` added to eframe's features in `Cargo.toml` (adds `arboard` /
  `smithay-clipboard` to egui-winit; version unchanged). USER_MANUAL: copy and paste note,
  Public keys step 1.
- Verified on Windows 11 (throwaway workspace, made-up text on the clipboard, the user's
  clipboard restored, never printed): Ctrl+V into the Public keys box and Ctrl+A / Ctrl+C back
  out (same text), the same in the file window's path bar (extra window); fmt, clippy, tests.
  Not verified here: Linux (X11 / Wayland) and macOS clipboard at run time (CI builds them).

## [2026-11-20] — Telepad 0.8.4
- New: **file operations** in the file window (#63) — new folder (F7) / new file, rename
  (F2), delete (Del, one confirmation listing every item with its size), properties,
  permissions (checkboxes or octal, optionally everything inside), copy path; on both
  sides, from each pane's toolbar or the right-click menu; per-item errors.
- New: **editor** (#64) — double-click, Edit or F4 opens a file of either side in a
  VS Code-like editor window: tabs, line numbers, syntax colours, find / replace (regex),
  go to line, indent, status bar; saves keep line endings, encoding and permissions, and
  ask before overwriting a file that changed on the host.

## [2026-11-20] — fix(ui): copy and paste do not reach the system clipboard in text fields
- Issue #71 created on GitHub (found while testing #64)
- Scope: workspace `Cargo.toml` (eframe built without its `clipboard` feature) / gui
- Labels: bug

## [2026-11-20] — Tested and merged: built-in editor (#64)
- PR #70 merged (CI green on Windows, macOS, Linux, `db-live`, `files-live`); issue closed.
- Tested on Windows 11 against the lab containers, a throwaway database and a scratch
  folder (see the #64 entry below for the walk-through).
- Fixed while testing: the text field drops its selection without focus, so find / replace
  keep their own current match; `$2_` in a regex replacement is group 2 then `_`; Enter in
  Go to line no longer also adds a newline; diff box height; long paths no longer push
  Save / Find out of the window; current line visible in the light theme.

## [2026-11-20] — feat(files): built-in VS Code-like editor for local and remote files (#64)
- Issue #64 addressed on GitHub (branch `64-editor`).
- Core: `files/text.rs` (decode / encode keeping CRLF, BOM and the final newline; binary,
  non-UTF-8 and > 10 MiB refused with the reason; find / replace with match case, whole word,
  regex, `$1` groups even before `_`; go to line; indent / outdent), `files/syntax.rs`
  (language by file name, folder and `#!`; small line lexer for shell, YAML, JSON, TOML,
  INI / conf, .env, Dockerfile, nginx, Python, JavaScript, TypeScript, PHP, SQL, Markdown,
  Rust), `files/edit.rs` (read / save locally and over SFTP: `.telepad-part` + rename, mode
  and owner kept, links followed, `Stamp` size / mtime check → `SaveError::Changed`).
  New dependency `regex` 1.13.2.
- App `editor.rs`: tabs per file window, dirty state from the draft text, one save at a time,
  conflict (Overwrite / Reload / Show diff via `hostsync::line_diff`), unsaved-changes
  question for a tab, the editor window, the file window and Telepad; `OpKind::Edit` (F4),
  `FmMsg::Editor`, `FmEffect::Load` / `Save` (run on the window's worker / SFTP connection).
  7 `update()` tests.
- GUI `views/text_editor.rs`: editor window with tab bar (unsaved ●), path, find / replace /
  go-to-line bar, conflict box with diff, status bar (Ln / Col, indentation, language menu,
  LF / CRLF, UTF-8 / BOM), line-number gutter fixed when scrolling sideways, current line,
  match highlights, VS Code Dark+ / Light+ colours; double-click / Edit / F4 in the panes.
- Docs: USER_MANUAL "Editor", README, SECURITY, AGENTS.
- Verified: fmt, clippy, all tests (text / syntax / edit unit tests, live SFTP test: CRLF
  round trip, mode 640 kept, no part file left, changed-on-host refusal, save through a
  link, binary refused); GUI on Windows 11 (second monitor, throwaway workspace, lab
  container and a scratch folder): open by double-click and F4, colours (YAML, nginx,
  shell), unsaved dot, save, conflict box + diff + Reload + Overwrite, find / replace (regex,
  `$2_$1`, replace one / all), Esc, undo, go to line 2500, Tab indent, binary file refused,
  unsaved question on tab close / file window close / Telepad close (Save, Don't save,
  Cancel), local CRLF file kept CRLF, light theme. Not verified here: the Unix-only local
  test (mode and link), which runs on Linux / macOS CI.

## [2026-11-20] — Tested and merged: file operations (#63)
- PR #68 merged (CI green on Windows, macOS, Linux, `db-live`, `files-live`); issue closed.
- Tested on Windows 11 against local lab containers (SFTP and no-SFTP), throwaway database
  and scratch folders: new / rename / delete / properties / permissions / copy path on both
  sides, per-item errors, keys ignored while typing in a field.
- Fixed while testing: a Unix test looked inside a folder after removing its x bit.

## [2026-11-20] — feat(files): file operations — new, rename, delete, permissions (#63)
- Issue #63 addressed on GitHub (branch `63-file-operations`).
- Core `files/ops.rs`: `Fs` trait (`LocalFs`, `Sftp`), `check_name` (one path element;
  Windows-invalid characters locally), new folder / file (`Sftp::create_new`, exclusive),
  rename (never replaces; case-only rename allowed on Windows / macOS), recursive delete and
  measure (links removed, never followed; per-item errors; stops at 100 000 entries),
  recursive chmod (contents before their folder; folders `dir_mode` = +x where r, files
  `file_mode` = rw bits, x only if already executable, no setuid / setgid / sticky).
  `perm_text` shows `s` / `t`.
- App: `OpKind`, `Dialog` / `DialogKind`, `FileOp`, `op_blocked` (hosts without SFTP keep
  their side read-only), `Ask` / `Confirm` / `Measured` / `OpDone` / `CopyPath`; 7 new
  `update()` tests. Runtime: operations on the window's worker thread (reuses its SFTP
  connection; stopped when the window closes); copy path via `arboard`.
- GUI: toolbar per pane, right-click menu, F7 / F2 / Del (not while typing), dialogs for
  new / rename / delete (item list, sizes, total, cannot-be-undone warning) / properties /
  permissions (checkboxes + octal, recursive), red per-item error list with Dismiss.
- Docs: USER_MANUAL "Managing files", README, SECURITY, AGENTS.
- Verified: fmt, clippy, all tests; live SFTP test (unicode / quote names, `..`, exists,
  recursive chmod incl. a mode without x, link not followed, delete); GUI on Windows 11
  (second monitor) against the lab: new folder / file on both sides, F2 rename, duplicate
  name error, right-click menu, permissions 2770 recursive (checked with `ls -l`),
  multi-select delete with counts, per-item error (read-only folder), properties, copy
  path, host without SFTP. Not verified here: the Unix-only local tests (links, chmod),
  which run on Linux / macOS CI.

## [2026-11-19] — Telepad 0.8.3
- Fixed: hosts with an option that takes several arguments (e.g. `LocalForward 30001
  127.0.0.1:30001`) broke every ssh connection with "Missing target argument" — the
  generated `telepad.ssh_config` quoted the whole value. Options are now written exactly as
  entered; the file is regenerated on the next start.

## [2026-11-19] — Telepad 0.8.2
- New: **Open files…** (#62) — a WinSCP-style window per host: this computer on the left,
  the host on the right; upload / download by buttons, F5 or drag and drop, overwrite
  question (Overwrite / Skip / Newer only / Apply to all), progress with speed and Cancel.
  Over SFTP; hosts without SFTP use `scp`; rsync (with a dry-run preview) when both sides
  have it. Last folders are remembered per host.

## [2026-11-19] — Tested and merged: file window (#62)
- PR #65 merged (CI green on Windows, macOS, Linux, `db-live`, `files-live`); issue closed.
- Tested on Windows 11 against local lab containers (SFTP and no-SFTP), throwaway database,
  second monitor: open / close / exit end the ssh process, browsing, sort / filter / hidden,
  transfers by buttons, F5 and drag and drop, overwrite question, 300 MiB upload + Cancel,
  scp fallback modes, host down + Retry.
- Fixed while testing: spinner next to a failed connect.

## [2026-11-19] — feat(files): WinSCP-style file window (#62)
- Issue #62 addressed on GitHub (branch `62-file-window`).
- Core `files/`: own SFTP v3 client over `ssh -s <alias> sftp` (pipelined, 16 × 32 KiB),
  fallback for hosts without SFTP (`sh` listing + `scp -O`, uploads without `-p` so Windows
  modes never make files world-writable), rsync (both-sides check, dry run, `--protect-args`,
  no `--delete`), transfer plan (recursive, existing files) and run (`.telepad-part` then
  rename, mtime kept, cancel). `store`: last folders per host (`files_paths:<alias>`).
  `expand_home("~")` now returns the home folder.
- App `files.rs` (+ `tests_files.rs`): sessions, panes, sort / filter / hidden, transfers
  with progress and speed, overwrite question (Overwrite / Skip / Newer only / Apply to all),
  rsync preview → Run. GUI: **Open files…** in the host header opens one native window per host;
  drag and drop, F5, double-click to open folders.
- Test lab `tests/sshd/` (Alpine OpenSSH + sftp-server + rsync; `NO_SFTP=1`) and CI job
  `files-live`.
- Docs: USER_MANUAL "Files", README, SECURITY, AGENTS (fifth write exception, architecture).
- Verified: fmt, clippy, all tests, live tests against the lab (SFTP, fallback, rsync check);
  GUI on Windows 11 (second monitor) against the lab: browse, upload / download of a folder
  tree, drag and drop, overwrite question (Newer only, Apply to all + Overwrite), 300 MiB
  upload with progress and Cancel (no part file left), scp fallback upload / download with
  correct modes. Not verified: rsync copy from Windows (rsync not installed here; the
  rsync run is covered on Linux CI), macOS / Linux GUI.

## [2026-11-19] — Milestone "File manager (WinSCP-style)" (#62, #63, #64)
- Milestone 2 created on GitHub; three issues, all `enhancement`
- #62 feat(files): WinSCP-style file window — local and remote panes with transfers
  (scope: core `files` module over `ssh -s sftp`, app, gui; new write exception)
- #63 feat(files): file operations — new, rename, delete, permissions (depends on #62)
- #64 feat(files): built-in VS Code-like editor for local and remote files (depends on #62)

## [2026-11-19] — Telepad 0.8.1
- New: **Host Management** (#58) — ☰ → Host Management… shows Telepad's hosts next to
  `~/.ssh/config` (or another config file): compare per host, copy / edit / delete on
  either side, Merge / Replace / Sync, preview, then Apply with a timestamped backup of
  the config; comments, Include, Match and Host * stay as they are.

## [2026-11-19] — Tested and merged: Host Management (#58)
- PR #59 merged (CI green on Windows, macOS, Linux); issue closed.
- Tested on Windows 11 with a throwaway database and a made-up config (second monitor,
  200 %): compare, Sync conflict, Merge / Replace, add / edit / rename / delete, preview,
  Apply with backup, outside-change refusal, Reload with pending changes.
- Fixed while testing: preview height in a small window, shared-line aliases listed,
  Reload allowed with pending changes.

## [2026-11-19] — feat(hosts): Host Management window (#58)
- Issue #58 addressed on GitHub (branch `58-host-management`).
- Core `hostsync.rs`: block-preserving config model, compare, apply (upsert / delete in
  place, new hosts before `Host *` / `Match`), line diff, safe write (changed-on-disk check,
  timestamped `.bak`, atomic, permissions kept). `store`: `apply_host_changes` (one
  transaction), `hostsync_config_path` setting.
- App: `hostsync.rs` (pending per side, Merge / Replace / Sync with conflicts, edit / add
  form, preview, apply), 6 `update()` tests. GUI: `views/host_sync.rs`, menu entry,
  runtime load / pick / apply, icons SYNC / ARROW_LEFT / ARROW_RIGHT / DESKTOP / EQUALS /
  NOT_EQUALS.
- Docs: USER_MANUAL (Host Management), README, AGENTS.
- Verified: fmt, clippy, all tests (core 106, app 60, gui 5); GUI with a throwaway database
  and a made-up config file (never the real ~/.ssh/config): compare, Sync with a conflict,
  preview diff, Apply (backup written, comments / Include / Match / Host * / shared line
  kept, Telepad host added), shared-line rows, Add to config with an option, preview in a
  small window. Not verified: macOS / Linux file permissions (CI only).

## [2026-11-19] — feat(hosts): Host Management window — compare and sync Telepad hosts with an OpenSSH config
- Issue #58 created on GitHub
- Scope: core (config parse / write with backup, compare), app, gui (new window), docs
- Labels: enhancement

## [2026-11-19] — Telepad 0.8.0
- New: **database browser** (#52, #53, #54) — **Open database…** for MariaDB / MySQL /
  PostgreSQL in containers and on hosts, through the host's SSH login: HeidiSQL-style
  window with tree, data grid (filter, sort, edit / insert / delete with Post), queries
  (cancel, confirmation for dangerous statements), table structure editor, Read-only
  switch, saved connections, passwords optionally in the OS password store.
- `telepad.db` schema v3 (new `db_connections` table). Older Telepad versions cannot open
  a database that 0.8.0 has opened; update every copy that shares the file.

## [2026-11-19] — Tested and merged: database browser (#52, #53, #54)
- PR #55 merged (all CI green incl. macOS / Linux and the new `db-live` job); issues closed.
- Tested on Windows 11: gate checks, live driver tests (MariaDB 11, MySQL 8.4,
  PostgreSQL 17), GUI end to end through a local SSH lab with made-up data (filter, sort,
  cancel of a running query added to the coder's run); real host dockercenter: read-only
  SSH forward to a container reached MariaDB, no login or write.
- Not verified by hand: macOS Keychain, Linux Secret Service (built and tested in CI).

## [2026-11-19] — feat(db): HeidiSQL-style database browser (#52, #53, #54)
- Issues #52, #53 and #54 addressed on GitHub (one branch, `52-db-browser`).
- Core `db/`: detection of database containers / host listeners, `ssh -N -L` tunnel
  (closed on drop and on exit), `Session` on the `mysql` 28 / `postgres` 0.19 drivers
  (databases, schemas, tables, structure, pages, queries with cancel, transactional row
  edits with a one-row check, DDL), SQL helpers (quoting, statement split, danger and
  read-only checks), structure editor SQL (`ddl`), OS password store (`keyring` 4).
  `store`: schema v3, `db_connections` table (no passwords).
- App: `db.rs` (sessions, drafts, `DbMsg` / `DbEffect` / `DbJob`), 13 `update()` tests.
- GUI: `views/database.rs` (native window per connection: login, tree, Host / Database /
  Table / Data / Query tabs, structure editor, confirmations, value viewer), runtime worker
  thread per connection, **Open database…** in the container menu and host header.
- CI: `db-live` job with MariaDB 11 and PostgreSQL 17 service containers.
- Docs: USER_MANUAL (Database browser), README, SECURITY, AGENTS (fourth write exception).
- Verified: fmt, clippy, all tests; live tests against MariaDB 11, MySQL 8.4 and
  PostgreSQL 17 containers; GUI end to end through a local SSH lab container (made-up
  data): detection, user from container env, saved password (Windows Credential Manager,
  not in telepad.db), tree, data grid, edit / insert / post, invalid value error, Read-only,
  dangerous-query confirmation, run current statement, structure add column, typed-name
  confirmation, tunnel closed with the window and on exit. Not verified: macOS Keychain and
  Linux Secret Service (CI builds only), real hosts.

## [2026-11-19] — Milestone "Database browser (HeidiSQL-style)" (#52, #53, #54)
- Milestone 1 created on GitHub; the database browser split into three issues, all `enhancement`
- #52 feat(db): HeidiSQL-style database browser — connect, browse tables and run queries
  (scope: core `db` module — detection, SSH tunnel, drivers —, app, gui, docs)
- #53 feat(db): edit, insert and delete rows in the database Data grid (depends on #52)
- #54 feat(db): edit table structure — columns, indexes, foreign keys (depends on #52)
- Owner decisions: new connections editable; always over SSH; saved connections, password optionally in the OS secure store (`keyring`)

## [2026-11-18] — Telepad 0.7.1
- New: **☰ → Public keys… (add / revoke)**: add or revoke one SSH public key on many hosts
  at once, after a typed confirmation, with a result per host; refuses to revoke the key
  Telepad logs in with (#49).

## [2026-11-18] — Tested and merged: #49
- Windows 11 x86_64: fmt, clippy, 112 tests, release build; CI on Windows, macOS, Linux.
- GUI on a throwaway database: invalid key error, fingerprint (= `ssh-keygen -lf`), select
  all / indeterminate / filter, typed confirmation, Add and Revoke runs (unreachable hosts:
  clear "connection timed out" per host), lockout guard refused revoking the login key
  without starting ssh.
- Real hosts `backup` and `dockercenter` (owner's OK, owner's key): Add → dockercenter
  added / backup already present; Revoke → both removed, dockercenter file back to its
  original SHA-256, mode 600 kept, no temp files left; Add again → key left on both, as asked.
- Fixed while testing: window kept on screen with scrolling content; shorter refusal text.

## [2026-11-18] — feat(keys): add or revoke an SSH public key on selected servers (#49)
- Issue #49 addressed on GitHub.
- Core `authorized_keys.rs`: `PublicKey::parse` (type list, strict base64, embedded type,
  no options / private keys), `fingerprint` (= `ssh-keygen -lf`), remote add/revoke script
  (here-doc key, awk match on type + data, temp copy + `mv`, symlink refused),
  `login_keys` lockout guard, `apply_all` (bounded threads). `collector::run_script` /
  `base64` now `pub(crate)`.
- App: `KeysDraft` (text, filter, selected ids, typed confirmation), `KeyRun` results;
  `Msg::KeysOpen/Close/SelectAll/Toggle/Ask/ConfirmCancel/Run/KeyResult`,
  `Effect::ApplyKey`; 2 `update()` tests.
- GUI: `views/keys.rs` (☰ → Public keys…), runtime thread per run, icons KEY /
  CHECK_CIRCLE / X_CIRCLE.
- Docs: AGENTS.md (third write exception), USER_MANUAL, README, SECURITY.
- Verified: fmt, clippy, 112 tests (script run against a temp HOME with the local sh),
  release build. Not verified yet: real hosts and the GUI (tester).

## [2026-11-18] — feat(keys): add or revoke an SSH public key on selected servers
- Issue #49 created on GitHub
- Scope: telepad-core / telepad-app / telepad-gui (new key window, in-app write action)
- Labels: enhancement
- Owner decision: runs in-app after a typed confirmation (third read-only exception)

## [2026-11-18] — Telepad 0.7.0
- Faster refresh: live metrics every round, addresses / ports / updates every 6 h, OS and
  hardware facts once a day, hosts without SSH only pinged (#36).
- New: **Overview — Docker** page, containers of all hosts grouped by stack (#37).
- Overview buttons clearly look like buttons in light and dark theme (#38).
- Hosts menu is a ☰ button at the top right (#41).
- New: **Import from pasted text…** (OpenSSH config, JSON, or one host per line) (#42).
- New: drag hosts by their handle to reorder, in the host list and the table (#43).
- Fix: Merge import adds new hosts at the end of the list (#45).

## [2026-11-18] — Tested and merged: #45
- Windows 11 x86_64: fmt, clippy, 104 tests, release build; CI green on Windows, macOS, Linux (PR #46).
- GUI on a throwaway database: Merge-pasting `golf01` (new) and `bravo` (existing) into a custom
  order appended golf01 at the end; bravo kept its place with the new HostName;
  `telepad.ssh_config` in the same order. Replace order covered by the unit test.

## [2026-11-18] — fix(store): Merge import appends new hosts at the end (#45)
- Issue #45 addressed on GitHub.
- `store.rs`: `Store::import` numbers new rows after `MAX(sort_order)`; updated hosts keep
  their `sort_order`; Replace (table emptied first) keeps the import order. Test
  `merge_import_appends_new_hosts_and_keeps_the_saved_order`.
- `docs/USER_MANUAL.md`: Merge / Replace order.
- Verified: fmt, clippy `-D warnings`, 104 tests. Not verified yet: GUI import (tester).

## [2026-11-18] — fix(store): Merge import puts new hosts between existing ones
- Issue #45 created on GitHub (found while testing PR #44; related to #42, #43)
- Scope: telepad-core (`store.rs`, `Store::import`)
- Labels: bug

## [2026-11-18] — Tested and merged: #41, #42, #43
- Windows 11 x86_64: fmt, clippy `-D warnings`, 103 tests, release build pass; macOS / Linux
  via CI. Headless `telepad-check` unchanged (dockercenter collected, ccl clear error).
- GUI on a throwaway database (made-up hosts, documentation IPs):
  - #41: ☰ at the top right in dark and light theme, all menu items; bar wraps at 900 px.
  - #42: "Paste from clipboard" (test text put on the clipboard with the owner's OK),
    CRLF lines read, preview 2 added, import → User / Port in the generated ssh config.
  - #43: drag in host list and table, order kept after restart and in the ssh config,
    handles hidden with hints while searching.
- Found while testing (pre-existing, filed separately): Merge import gives new hosts
  `sort_order` 1, 2, … so they land between existing hosts instead of at the end.

## [2026-11-18] — feat(ui): reorder hosts by drag and drop (#43)
- Issue #43 addressed on GitHub.
- `store.rs`: `save_order` (one transaction; `sort_order` already in the schema).
- App: `Msg::MoveHost` / `OrderSaved`, `Effect::SaveOrder`; `drop_index`, `can_reorder`;
  selection and host state move with the host; a failed save reloads the database order.
- GUI: ⋮⋮ grip (`widgets::grip_handle`) as drag source, drop line + release on each row
  (`widgets::drop_target`) in the host list and the overview table; hidden with a hint while
  searching, grouping or sorting. Also moved a doc comment that #37 had detached from
  `worst_usage`.
- Files: `store.rs`, `msg.rs`, `table.rs`, `update.rs`, `lib.rs`, `tests.rs`, `runtime.rs`,
  `widgets.rs`, `icons.rs`, `views/panels.rs`, `views/overview.rs`, `views/mod.rs`, manual,
  AGENTS.md.
- Verified: fmt, clippy, tests; GUI on a throwaway database (4 made-up hosts): drag in the
  side bar and in the table, order kept after restart, generated ssh config in the new
  order, handles hidden with hints while searching. Not verified: on the real inventory
  (would change its saved order).

## [2026-11-18] — feat(import): import hosts from pasted plain text (#42)
- Issue #42 addressed on GitHub.
- `store.rs`: `parse_pasted` — JSON / OpenSSH config text via `parse_import`, otherwise
  `[alias] [user@]host[:port]` per line; unreadable lines and invalid hosts are listed.
- App: `Msg::PasteImport/PasteFromClipboard/ClipboardRead/PasteApply/PasteCancel`,
  `Effect::ReadClipboard`, `Drafts::paste`, `ImportDialog::skipped`; GUI paste window,
  menu item, skipped lines in the preview; `arboard` (already in the lock file via eframe).
- Files: `store.rs`, `msg.rs`, `state.rs`, `update.rs`, `lib.rs`, `tests.rs`, `runtime.rs`,
  `views/import.rs`, `views/panels.rs`, `views/mod.rs`, `Cargo.toml`s, manual, AGENTS.md.
- Verified: fmt, clippy, tests (parser + update flow); GUI: menu item, window, typed list
  with a bad line → preview "2 hosts, 1 left out (line 3)", cancelled (nothing imported).
  Not verified: "Paste from clipboard" button live (would read the user's clipboard).

## [2026-11-18] — fix(ui): Hosts menu as icon-only hamburger at the top right (#41)
- Issue #41 addressed on GitHub.
- `views/panels.rs`: the menu is an icon-only ☰ button (tooltip) placed in the top-right
  corner as its own child UI; the rest of the top bar wraps in the width left of it.
- Docs: README, manual (Window layout, every "☰ Hosts →" reference), AGENTS.md.
- Verified: fmt, clippy, tests; release GUI at 2400 px (menu opens, all items) and 900 px
  (menu stays top-right, bar wraps). Not verified: light theme (left to tester).

## [2026-11-18] — Issues #41, #42, #43 created
- #41 fix(ui): Hosts menu as icon-only hamburger at the top right — scope `telepad-gui`, label enhancement
- #42 feat(import): import hosts from pasted plain text — scope core / app / gui, label enhancement, depends on #41
- #43 feat(ui): reorder hosts by drag and drop in host list and overview table — scope core / app / gui, label enhancement
  (`sort_order` already in the schema, no migration)

## [2026-11-18] — chore: project skills, #34 status
- `.claude/skills/` (planner, coder, tester, reviewer, shared API notes) copied from the
  senopati project and adapted to Telepad (`telepad-check`, GitHub, `telepad.db`).
- #34 status changed: ready-for-review → closed.

## [2026-11-18] — Tested and merged: #36, #37, #38 (PR #39)
- Windows 11 x86_64: fmt, clippy `-D warnings`, 98 tests, release build pass; macOS / Linux
  left to CI (no local targets).
- Headless `telepad-check` on dockercenter, backup, nas72, ccl matches direct read-only ssh
  (OS, kernel, cores, updates 5/1 and 314/76, reboot flag, 115 / 10 listeners, 85/85
  containers); refused key and unreachable host reported clearly, whole run 10 s.
- GUI after 3 automatic rounds: dockercenter updated 0 s ago, OS / CPU and
  addresses / ports / updates kept from the read 2 min earlier; ccl only pinged (1.6 s,
  "SSH is tried again when the host answers ping"); Docker overview and both overview
  buttons checked in dark and light theme; usable at 900 px width.

## [2026-11-18] — feat(ui): Docker overview and overview buttons checked on real data (#37, #38)
- Issues #37 and #38 addressed on GitHub (PR #39); status ready-for-review.
- Release GUI against the real inventory: Docker page shows 68 stacks / 324 containers on
  31 hosts with Portainer and compose controls, in dark and light theme.
- Fix found while checking: untagged images (`sha256:…`) and `docker.io/` names widened the
  image column and pushed IPs / ports off screen; `Container::short_image` now shortens them
  (full name on hover).
- Fix found while checking: the inactive overview button's outline was too pale in the light
  theme; it now uses the dark accent text colour there.
- Files: `model.rs`, `views/docker_overview.rs`, `widgets.rs`, `tests.rs`.

## [2026-11-18] — perf(collector): tiered collection verified on real hosts (#36)
- Issue #36 addressed on GitHub (PR #39); status ready-for-review.
- `telepad-check --json` on the full inventory: 49 SSH hosts collected with OS, CPU,
  addresses, ports, updates and containers; failures only from existing access problems.
- Live tier against real hosts skips HOSTNAME/OSRELEASE/UNAME/CPUINFO/IPADDR/LISTEN/UPDATES:
  `backup` 5.9 s → 1.6 s, `dockercenter` (85 containers) 5.3 s → 4.5 s per round.
- Files: `script.sh`, `collector.rs`, `state.rs`, `update.rs`, `msg.rs`, `tests.rs`,
  `views/detail.rs`, `widgets.rs`, `docs/USER_MANUAL.md`, `AGENTS.md`.

## [2026-11-18] — perf(collector): tiered collection, Docker overview, overview buttons (#36, #37, #38)
- Issues #36 (enhancement), #37 (enhancement), #38 (bug, accessibility) created on GitHub.
- #36: `script.sh` tiers `TP_STATIC` (daily: hostname, OS, kernel, CPU model) and `TP_SLOW`
  (6 h: addresses, listening ports, updates / reboot); live metrics every round.
  `collector::Scope` + `carry_over` keep skipped facts; Refresh, new/edited hosts and a
  reboot read everything. Hosts down without ping reply are only pinged until they answer
  (ssh still every 10 min).
- #37: "Overview — Docker": containers of all hosts grouped by stack (`docker_stacks`).
- #38: overview buttons filled with the accent colour when shown, outlined otherwise.

## [2026-11-17] — Telepad 0.6.1
- Update check no longer uses the GitHub API, so offices sharing one IP see updates again;
  failed checks retried after 30 minutes (#34).
- New: **Install automatically** in Software update… (off by default) (#34).

## [2026-11-17] — fix(update): check via github.com, retry after failures, automatic install (#34)
- Cause: the check used `api.github.com` without a token (60 requests/hour per public IP,
  shared by a whole office behind NAT); the automatic check failed silently and only
  retried after 6 h, so no update button appeared.
- `update.rs`: latest tag from the `github.com/<repo>/releases/latest` redirect
  (`tag_from_location`, repo and semver checked), downloads from `releases/download/<tag>/`
  (`web_check`, presence probed via the `.sha256`); API only as fallback.
- Failed checks retried after 30 min (`RETRY_AFTER_FAILURE`); the error shows in
  Software update….
- `update_auto_install` (off by default): newer release with a download for this OS is
  installed in the background after a successful check; restart stays the user's click.
- Verified from the office network with the API limit at 0: check found 0.6.0 in under 2 s,
  full download + SHA-256 + replace of a scratch `telepad.exe` succeeded.

## [2026-11-17] — Telepad 0.6.0
- Maintenance flags: reboot needed, pending / security updates, OS end of support, in a
  sortable Flags column, cards, host list and the host page (#25).
- Theme switch: System / Light / Dark, readable colours in both (#27).
- Docker actions in a terminal that shows the command first: shell, logs, start / stop /
  restart / pause / resume / kill / remove, compose up / down / restart / stop; How it
  runs (rebuilt `docker run`, compose files, secrets masked); Open in Portainer (#26).
- Docker Swarm and Kubernetes: cluster panel, badge, degraded flag, one cluster shown
  once; service / node / stack and workload actions in a terminal (#28).
- App icon (#21); IdentityFile picker lists the keys in `~/.ssh` and explains keys whose
  permissions are too open (#23).

## [2026-11-17] — feat(cluster): Docker Swarm and Kubernetes panel and actions (#28)
- `script.sh` `===SWARM===` (managers: cluster ID, nodes, stacks, services, tasks not
  running; workers: role only) and `===KUBE===` (kubectl / k3s / microk8s, `sudo -n`
  only; nodes, workloads, problem pods filtered on the host, pod count). Read-only,
  `timeout 15` per call, output capped.
- `cluster.rs`: model, parsers (fixtures `swarm_manager.txt`, `kube_k3s.txt`), problems,
  badge, cluster key. `HostReport.cluster`.
- `docker_actions.rs`: `Plan` generalised (docker / compose / kubectl, replica prompt in
  the terminal for scale); Swarm service logs / rolling restart / scale, node drain /
  pause / activate, stack rm (`yes`); Kubernetes logs / rollout restart / scale. Names
  validated (Swarm names, DNS-1123, node IDs, known kubectl tools).
- `telepad-app`: `host_flags` (cluster flag first), `host_urgency`, `cluster_shown_by`,
  Swarm / Kubernetes messages (Swarm changes only from managers).
- UI: Cluster section (nodes, services, stacks, failing tasks; k8s nodes, workloads,
  problem pods) with action menus; Docker cell badge; "Same cluster as …" link.
- Verified (read-only) on a real Swarm manager reachable under two aliases: 1 node, 8
  stacks, 20 services shown; second alias shows "Same cluster as …"; service logs
  script ran end to end. No Kubernetes host available: covered by fixtures. Write
  actions not run on production.

## [2026-11-17] — feat(docker): container and compose actions in a terminal, How it runs (#26)
- Owner decision: option A, terminal only. AGENTS.md read-only rule gets its second exception.
- `docker_actions.rs`: `ContainerAction` (shell, logs, start/stop/restart/pause/resume/kill/
  remove, offered by state), `StackAction` (logs, up, restart, stop, down), `Plan` → POSIX
  script that prints the command and waits for Enter / `yes`; IDs, project names and label
  paths validated and single-quoted; Docker or Podman, `sudo` asks in the terminal.
- "How it runs": read-only `docker inspect` + compose files over BatchMode ssh →
  rebuilt `docker run` (network name for Portainer's network IDs), secrets masked.
- Collector: shared `run_script`; `docker_action_args` like the BMC setup (base64 script).
- UI: ☰ per container, Compose menu per compose stack, Open in Portainer / "change it in
  Portainer" for Portainer stacks, How it runs window with Copy.
- Verified on a real Docker host (read-only only): menus and states, How it runs, compose
  and container Logs scripts end to end. Write actions not run on production containers;
  covered by unit tests and an `sh -n` syntax check.

## [2026-11-17] — feat(ui): System / Light / Dark theme switch (#27)
- `ThemePref` saved as `ui_theme` in `settings`; `Msg::SetTheme`; combo in the top bar.
- Own colours moved into a per-theme `Palette` (text colours ≥ 4.5:1 on the panel, usage-bar
  fills ≥ 4.5:1 under egui's bar text), enforced by a contrast test.
- Verified on Windows: light theme overview and host page readable (screenshots deleted).

## [2026-11-17] — feat(collector): overview flags for reboot, pending updates, end-of-life OS (#25)
- `script.sh` `===UPDATES===` (read-only, offline): host date, reboot flag
  (`/var/run/reboot-required` + packages, `needs-restarting -r`, or running kernel older
  than the newest installed RPM kernel), pending/security update counts (apt-check /
  `apt-get -s`, dnf/yum `check-update --cacheonly [--security]`, apk).
- `eol.rs`: end-of-support table (Ubuntu, Debian, CentOS/Stream, RHEL, Rocky, Alma, Oracle,
  Alpine, openSUSE Leap) and date arithmetic against the host's date; `OsRelease` now
  carries `ID`/`VERSION_ID`; `HostReport.maintenance`.
- `telepad-app`: `maintenance_flags` (severity-ordered), `urgency`, sortable `Flags` column.
- UI: Flags column (table), flag chips (cards), most-urgent icon (compact list),
  Maintenance section (detail).
- Verified against real hosts (read-only): Ubuntu 16.04 / 20.04 and CentOS 7 flagged EOL;
  RHEL 8 security count fixed (advisories → packages, 184 of 247); reboot known on RPM
  hosts via the kernel check; flags visible in the overview and host list.

## [2026-11-17] — feat(cluster): Docker Swarm and Kubernetes panel (view first, then manage)
- Issue #28 created on GitHub
- Scope: telepad-core (script.sh, parsers, model), telepad-app, telepad-gui (cluster panel)
- Labels: enhancement — phase 2 (management) depends on the #26 decision

## [2026-11-17] — feat(ui): light / dark / system theme switch
- Issue #27 created on GitHub
- Scope: telepad-gui (theme switch, colour contrast), telepad-core (`ui_theme` setting), telepad-app
- Labels: enhancement

## [2026-11-17] — feat(docker): container shell, actions and compose/run command view (Portainer-like)
- Issue #26 created on GitHub
- Scope: telepad-core (remote commands), telepad-app, telepad-gui (Docker section)
- Labels: enhancement — needs the owner's decision on relaxing the read-only rule

## [2026-11-17] — feat(collector): overview flags for reboot needed, pending updates and end-of-life OS
- Issue #25 created on GitHub
- Scope: telepad-core (script.sh, parse, model, EOL table), telepad-app, telepad-gui
- Labels: enhancement

## [2026-11-17] — fix(ui): choosing an IdentityFile on macOS; key permission hint (#23)
- Host editor: **Browse…** opens in the current key's folder or `~/.ssh` (hidden on
  macOS/Linux, so it was unreachable from the home folder), with a Cmd+Shift+. hint; an arrow
  next to the field lists the private keys in `~/.ssh` (`find_ssh_keys` reads only each
  file's first line; `.pub`, `known_hosts`, `config`, PuTTY `.ppk` are skipped).
- ssh's "UNPROTECTED PRIVATE KEY FILE … bad permissions" is now reported as
  "private key … is readable by other users … run: chmod 600 <key>" instead of
  "authentication failed" (reported on macOS with a 0644 key).
- Verified on Windows: the editor's key list offered the four OpenSSH keys in `~/.ssh` and
  skipped `.ppk`/`.pub`/text files; tests for key detection, the editor flow and the error
  text. Not verified on a Mac: the macOS dialog starting in `~/.ssh`.

## [2026-11-17] — feat(ui): Telepad app icon (#21)
- Original icon (rounded blue gradient square, white "T", green online dot) drawn by
  `scripts/make-icon.py`; `assets/icon/` holds PNG (256, 1024), `.ico` (16–256) and `.icns`.
- Windows: `build.rs` embeds the icon and version info in `telepad.exe`; installer uses it
  (`SetupIconFile`). All platforms: window icon via `ViewportBuilder::with_icon`.
  macOS: `Telepad.app/Contents/Resources/telepad.icns` + `CFBundleIconFile`. README header.
- Verified on Windows: icon extracted from the built exe, title-bar icon in the running
  app, file properties show "Telepad" 0.5.0.

## [2026-11-17] — Telepad 0.5.0
- Windows installer (`…-windows-x86_64-setup.exe`, per-user) next to the portable zip (#10).
- macOS `Telepad.app` in a `.dmg` per architecture, ad-hoc signed, not notarized (#9).
- Installed copies keep data in the per-user folder; portable zips keep it next to the
  program (`portable` marker).
- Overview: sortable, resizable table (#4) or cards (#16); bigger Overview button; Add host
  in the Hosts menu (#16); compact host list with grouping by status (#8).
- Fixes: detail header and top bar wrap (#5), missing-glyph boxes (#6), Windows `.sha256`
  line ending (#7); import of any host-list JSON and one-click `~/.ssh/config` import.

## [2026-11-17] — feat(release): macOS Telepad.app in a .dmg (#9)
- `package-unix.sh` on macOS also builds `Telepad.app` (Info.plist, both programs, licences),
  ad-hoc signs it (`codesign -s -`; no Apple Developer account, so not notarized) and packs
  it with an Applications link into `telepad-<ver>-macos-<arch>.dmg` (+ LF `.sha256`).
- No portable marker in the app: data in `~/Library/Application Support/Telepad`.
- Self-update inside a `.app` re-applies the ad-hoc signature after swapping the executable
  (`platform::after_self_update`), so the bundle stays valid.
- Release workflow mounts each `.dmg` read-only and checks the Applications link, both
  executables, no marker, `plutil -lint`, `codesign --verify`, `telepad-check --help`.
- Not verified on a real Mac: install by drag, first start through Gatekeeper, and an
  in-app update of the bundle (CI only).

## [2026-11-17] — feat(release): Windows installer alongside the portable zip (#10)
- `installer/telepad.iss` (Inno Setup 6): per-user install to `%LOCALAPPDATA%\Programs\Telepad`
  (no admin), Start-menu entry, optional desktop icon, uninstaller; data is kept.
- Data folder: `--db` / `TELEPAD_DB` > next to `config` > next to the exe when portable
  (`portable` marker, or an existing `telepad.db`) > per-user folder (`%APPDATA%\Telepad`,
  `~/Library/Application Support/Telepad`, `~/.local/share/telepad`). Zips ship the marker,
  so portable copies behave as before; `config` is also looked for in the data folder.
- `package-windows.ps1 -Installer` builds `telepad-<ver>-windows-x86_64-setup.exe` (+ LF
  `.sha256`); the release workflow installs Inno Setup, builds it, verifies every `.sha256`,
  and smoke-tests a silent install → `telepad-check --help` → silent uninstall.
- Verified locally: a copy with the marker created its database next to itself, a copy
  without it in `%APPDATA%\Telepad` (test folder removed afterwards); zip contains `portable`.

## [2026-11-17] — feat(ui): overview cards, bigger Overview button, Add host in Hosts menu (#16)
- Overview **Table | Cards** switch (saved as `ui_overview_cards`); cards wrap to the width,
  follow search and a **Sort by** picker (`Msg::SetSort`, `SortKey::ALL`).
- Large full-width **Overview — all hosts** button; Add host removed from the host list;
  Hosts menu grouped Add / Import / Export.
- Verified on Windows with 65 real hosts: button 38 units tall, cards in 11 rows, setting
  saved, menu items present. Sort-by picker driven with real mouse clicks on test hosts:
  inventory zeta,alpha,mike → Host alpha,mike,zeta → reverse zeta,mike,alpha.
- Manual (Overview: Table / Cards) and the packaged README.txt use the new menu labels.

## [2026-11-17] — tested: #8 passes
- Windows 11, release build, 65 real hosts (read-only): compact view by default; Group by
  status → Down (16), Up (49); Detailed + grouped stored as `ui_compact_host_list=0`,
  `ui_group_by_status=1` and restored after a restart. fmt, clippy, 62 tests, release
  build; diff scanned.

## [2026-11-17] — feat(ui): compact host list, group by status (#8)
- Host list: **Compact** view (default) — one line per host with the worst of CPU / RAM /
  disk on the right, details on hover — or the previous **Detailed** rows; optional
  **Group by status** (Down / Up / Not checked yet, collapsible, down first).
- Both choices are saved in the `settings` table (`ui_compact_host_list`,
  `ui_group_by_status`) via `Effect::SaveUiPrefs`, loaded with `Msg::Started`.
- Logic in `telepad-app` (`host_list_groups`, `worst_usage`, `Msg::SetCompactHostList`,
  `Msg::SetGroupByStatus`) with 3 new tests; store round-trip test in core.
- Verified on Windows against 65 real hosts (read-only): default compact; Group by status
  showed Down (16) and Up (49); Detailed + grouped saved as 0/1 in the database and restored
  after a restart.

## [2026-11-17] — tested: #7 passes
- Release dry run on PR #14: all five platform packages verified with `sha256sum -c` /
  `shasum -c` (no CR) — windows, linux x86_64/aarch64, macos x86_64/aarch64 "zip: OK".

## [2026-11-17] — fix(release): Windows .sha256 written with LF (#7)
- `package-windows.ps1` wrote the hash file with `Set-Content`, which ends the line with
  CRLF, so `sha256sum -c` looked for a file name ending in a carriage return and failed. It
  now writes `<hash>  <file>` with an LF ending and no BOM, like `sha256sum` does.
- Release workflow: every platform's package check fails on a CR in the `.sha256` and runs
  `sha256sum -c` (`shasum -a 256 -c` on macOS) against the zip.
- Verified on Windows: the new file ends with LF, has no CR or BOM, and `sha256sum -c` → OK.

## [2026-11-17] — tested: #6 passes
- Windows 11, release build: Docker stack headers on a real Docker host show
  "Host port → container" with the arrow (read-only collection); the glyph test covers every
  GUI string (incl. "→ Container" in Ports in use) and all icon constants, and fails without
  the fallback. fmt, clippy, 58 tests, release build; diff scanned.

## [2026-11-17] — fix(ui): "→" no longer renders as a box (#6)
- Cause: egui's proportional font (Ubuntu-Light + egui-icons) has no U+2192, so the
  `Host port → container` header in Docker stacks and the `→ Container` header in Ports in
  use drew an empty box (monospace port values were fine: Hack has it).
- Fix: `icons::definitions()` adds Hack as the last fallback of the proportional family, so
  any symbol the UI font lacks is drawn by the monospace font instead of a box.
- Guard: GUI test `every_character_in_the_ui_has_a_glyph` scans every string literal in
  `crates/telepad-gui/src` and every icon constant and checks both font families with the
  real font setup; it fails (naming file:line) without the fallback.
- Verified on Windows against a real Docker host (read-only): the headers show the arrow.

## [2026-11-17] — tested: #4 and #5 pass
- Windows 11, 200 % scaling, release build; documentation-IP test hosts (unreachable, so
  long errors fill the OS column). Automated with UI Automation and real mouse input.
- #4: Host sort asc / desc / third click restores inventory order; Address sorts
  numerically (192.0.2.9 < 192.0.2.10 < 192.0.2.30 < 198.51.100.2); dragging the
  Host|Description border 200 px moved the Description column 204 px; long description and
  error text cut with "…" inside their cells; CPU header stays in the window.
- #5: at the 1800 px (900-unit) minimum width every detail and top-bar button is inside the
  window (Delete and the loading count wrap to a second line).
- fmt, clippy, 57 tests and the release build pass; diff scanned for secrets.

## [2026-11-17] — fix(ui): detail header and top bar wrap instead of clipping (#5)
- Host detail header split into a wrapping identity row and a wrapping button row; order
  Open SSH/RDP, Copy ssh command, Refresh | Edit, Clone, Delete (destructive last).
- Top bar wraps too: at the 900-unit minimum width the loading count was cut off.
- Verified on Windows (200 % scaling) at 1800 px and 2560 px wide via UI Automation: every
  header and top-bar button lies inside the window; at minimum width Delete and the
  loading count move to a second line. Test used documentation-IP hosts only.

## [2026-11-17] — feat(ui): sortable, resizable overview columns (#4)
- Overview rebuilt with `egui_extras::TableBuilder`: click a header to sort (natural
  direction, reversed, then inventory order), caret icon shows the direction; drag header
  borders to resize; cells clip with "…" and show the full text on hover, so errors and
  long OS names no longer widen columns; sticky header, horizontal scroll when needed.
- Sorting lives in `telepad-app` (`table.rs`: `Sort`, `SortKey`, `overview_rows`, shared
  `fullest_disk`/`hottest`), changed only via `Msg::SortBy`; 4 new tests (click cycle,
  numeric columns, missing values last, numeric IP order + filter).
- Verified on Windows against 65 real hosts (read-only): CPU sort desc/asc/off and
  Address sort through UI Automation; screenshots checked for clipping and the arrow.
- Not verified by automation: dragging a column border (built into TableBuilder).

## [2026-11-17] — Telepad 0.4.1: macOS and Linux releases
- Release workflow builds and publishes windows-x86_64, linux-x86_64, linux-aarch64,
  macos-aarch64 and macos-x86_64 zips (+ `.sha256`) in one release; each zip is unpacked and
  checked (execute bits, `telepad-check --help`) before publishing. PRs touching release files
  run it as a dry run.
- `scripts/package-unix.sh` (macOS/Linux, optional cross target); `package-windows.ps1 -Publish`
  removed so a release always contains every platform.
- Fix: the self-updater now sets the execute bit on the new `telepad-check` on macOS/Linux
  (`platform::make_executable`); before, it would have become non-executable after an update.
- README: install steps for macOS (quarantine) and Linux (portal, terminals, glibc).
- Import is lenient: any JSON with a list of hosts (Telepad export of any version or app
  name, `{"hosts": [...]}`, a bare `[...]`, common field names); everything else is read as
  an OpenSSH config. New **Hosts → Import ~/.ssh/config** (no file dialog). Exports made
  before the rename import again.

## [2026-11-17] — refactor: Cargo workspace + Model–View–Update (#1)
- Workspace: `telepad-core` (inventory, ssh collection, parsers, platform, self-update; no GUI),
  `telepad-app` (State/Msg/Effect/`update()`; no GUI, no I/O), `telepad-gui` (egui views +
  runtime, binary `telepad`), `telepad-check` (CLI, no longer compiles eframe).
- `ui.rs` (2,400 lines) split into `views/` per screen, `widgets.rs`, `runtime.rs`, `app.rs`.
  Views read the model, edit drafts and return messages; `update()` is the only place state
  changes and is covered by 17 behaviour tests; the runtime is the only GUI code doing I/O.
- No behaviour change; same binaries, database and files. Docs (AGENTS, CONTRIBUTING, PR
  template) describe the rules; packaging script and CI updated for the workspace.

## [2026-11-17] — Telepad 0.4.0: first public release
- Published as Telepad (MIT OR Apache-2.0) at https://github.com/yohannaftali/telepad.
- Self-update from GitHub Releases: checks `releases/latest` at start and every 6 h,
  **Update now** downloads `telepad-<ver>-<os>-<arch>.zip`, verifies the `.sha256`,
  replaces `telepad` and `telepad-check`, offers Restart. `telepad-check --check-update`.
- Features carried over: SQLite host database with OpenSSH import/export, Docker stacks
  and container IPs/ports, ports in use, sensors incl. BMC via ipmitool, RDP-only hosts
  with ping status, OS logos, portable Windows zip.
- CI on Windows, Linux and macOS; tag-triggered release workflow.
