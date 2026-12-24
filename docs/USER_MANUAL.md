# Telepad user manual

How to use Telepad once it is [installed](../README.md#install). For a first run see the
[quick start](../README.md#quick-start). How the code works is in the
[developer guide](DEVELOPER_GUIDE.md).

Every screenshot comes from a demo lab with made-up host names, keys and stacks on
loopback and documentation addresses.

**Contents:** [How Telepad works](#how-telepad-works) · [Window layout](#window-layout) · [Workspaces](#workspaces) · [Tables](#tables) · [Overview](#overview) · [Groups and clusters](#groups-and-clusters) · [Portainers](#portainers) · [Docker / Podman](#docker--podman) · [Kubernetes and Docker Swarm](#kubernetes-and-docker-swarm) · [Container management at a glance](#container-management-at-a-glance) · [My Computer](#my-computer) · [Host detail](#host-detail) · [Refreshing](#refreshing) · [Adding, editing and removing hosts](#adding-editing-and-removing-hosts) · [Import and export](#import-and-export) · [Host Management](#host-management-compare-with-an-openssh-config) · [Files](#files-upload--download--manage--edit) · [Authorized keys](#authorized-keys-list-add-revoke) · [Database browser](#database-browser-mariadb--mysql--postgresql) · [Sensors on each computer](#sensors-on-each-computer) · [Fan speeds and BMC temperatures (IPMI)](#fan-speeds-and-bmc-temperatures-ipmi) · [Updates](#updates) · [Troubleshooting](#troubleshooting) · [Command line](#command-line)

## How Telepad works

Telepad runs on your computer only. It reaches your hosts with the same OpenSSH client and
keys you use in a terminal, and keeps what it knows in a few files next to each other.

```mermaid
flowchart TB
    you(["You"]) --> ui["Telepad window<br/>sidebar · workspaces · inner windows"]
    ui --> run["Background workers<br/>(the window never waits)"]
    run -->|"ssh -F telepad.ssh_config … sh -s<br/>read-only, see Update Strategy"| hosts["Hosts"]
    run -->|"sftp / scp / rsync,<br/>when you copy"| hosts
    run -->|"ssh -N -L tunnel,<br/>when you open a database"| dbs["Databases on the hosts"]
    run --> files[("telepad.db · preference.db · history.db · update.db")]
    ui -->|"Open SSH / RDP"| apps["Terminal · Remote Desktop"]
```

| File | Holds | Never holds |
|---|---|---|
| `telepad.db` | hosts, settings, saved database connections, Remote Desktop settings, security accept marks, the IOC list and per-host security options | passwords (database passwords go to the system password store, if you tick it) |
| `telepad.ssh_config` | the ssh config Telepad generates from `telepad.db` | — (rewritten on every change; do not edit) |
| `preference.db` | workspaces: which windows, where, which folders / files / database | file contents, passwords |
| `history.db` | transfers, file changes and SQL statements, 90 days | file contents, passwords (masked in SQL) |
| `update.db` | the [Update Strategy](#update-strategy) (pause, paused hosts, which checks run and how often), each host's last known OS / CPU info, addresses, ports, pending updates and security facts, its approved security state and last integrity / application scan | live metrics, passwords |

On macOS and Linux Telepad keeps `telepad.db`, `preference.db`, `history.db` and `update.db` (and
SQLite's `-wal` / `-shm` files next to them) readable by your user only (mode `600`);
if it cannot, the status bar says which file. On Windows the folder's permissions apply:
the per-user data folder (`%APPDATA%\Telepad`) is private; a portable copy next to the exe
is as private as that folder.

**What runs on a host.** Monitoring is one read-only shell script per round. Everything
that changes a host is something you start and confirm: a Docker action (shown in a
terminal), setting up the security read helper (shown in a terminal), adding or revoking a key (you type `add` / `revoke`), a database change (you see
the SQL and press **Run**), copying or changing files (Upload, Download, New, Rename,
Delete, Save).

## Window layout

Telepad is one window (like MikroTik WinBox): pages open as windows **inside** it.

```
--------------------------------------------------------------------------
Telepad | Refresh all | ▤ <own> ▾ | ▣ Hosts · 3 ▾ | Arrange | 2 up         ☰ |
--------------------------------------------------------------------------
Pages            | +-[Hosts]-[Docker / Podman]---------- _ □ × ⧉ + |
 My Computer     | | search | Table / Cards                     | |
 Hosts           | | web1  192.0.2.10  …  (right-click: menu)  | |
 Docker / Podman |  +---------------------------------------------+ |
 Authorized keys |        +-[Files — web1]---------- _ □ × ⧉ +     |
 Host Management |        | this computer | web1              |     |
                 |        +----------------------------------+     |
                 | [Host — db01]  (minimized)                      |
------------------------------------------------------------------
```

| Area | What it shows |
|---|---|
| **Top bar** | **Refresh all**, the **workspace** dropdown and the **window picker** (the window in front and how many are open; see below), **Arrange**, up/down/total counts, a spinner while hosts load, an **Update X available** button when a new release exists, and at the top right the **☰** menu (**Theme**, **Editor colours**, **Update Strategy…**, **Software update…**; Host Management and Authorized keys are in the sidebar, adding, importing and exporting hosts is on the Host Management page) |
| **Pages** (left sidebar) | One row per page in three sections: **Monitor** (**My Computer**, **Groups**, **Clusters**, **Hosts**), **Containers** (**Docker / Podman**, **Kubernetes**, **Docker Swarm**, **Portainers**) and **Tools** (**This computer files**, **Authorized keys**, **Host Management**, **Config**). The page in front is navy with a blue bar on its left edge; the others light up under the mouse. **This computer files** opens the file window of this computer (both panes this computer, the same as **Open files…** on My Computer). Host file and database windows open from a host: right-click its row, or use its window or a container's menu. The **▯** button at the top folds the sidebar to centred icons (sections become thin lines, the page name shows on hover); Telepad remembers it |
| **Workspace** | The open windows. Minimized windows wait in a strip at its bottom |
| **Status bar** (bottom) | Path of the database in use (hover: the generated ssh config), the Telepad version, and short messages |

**Windows inside Telepad.** A page opens **maximized**: it fills the workspace and follows when
the Telepad window or the sidebar changes size. A page that is already open comes to the front
with the size and place it has. The sidebar, the window picker and **×** lead back to the pages
behind it. Each window has a title bar:

- **Move**: drag the title bar (a maximized window gets its normal size back). **Resize**: drag the right edge, the bottom edge or the
  bottom-right corner. Windows stay inside the workspace.
- **Snap layouts** (#168, like Windows 11): while you drag a window by its title bar,
  - move the pointer to the **left** or **right edge** of the workspace: it fills that half;
    to a **corner**: that quarter; to the **top edge**: it is maximized. A blue rectangle
    shows where it will land; release to snap there;
  - move it near the **top centre**: a bar with four layouts appears (halves, two thirds +
    one third, thirds, quarters). Point at a part of a layout and release: the window fills
    that part;
  - **Esc** while dragging, or releasing anywhere else, just moves the window.

  The same layouts show when you hover the **Maximize** button; click a part to snap the
  window there. Dragging a snapped window away gives it back the size it had before the
  first snap. Snapped places are saved with the workspace like any other place.

  ![Snap layouts on the Maximize button of a file window](images/snap-layouts.png)
- **− (Minimize)** puts it in the strip at the bottom; click it there (or pick it in the
  window picker) to bring it back. Anything that leads to a window that is already open —
  **Edit** / F4 / double-click on a file (editor), **Open files…**, **Open database…**,
  **Log info**, a host in the list, a sidebar page — brings it back from the strip and to
  the front (a maximized window stays maximized). **Maximize** (the corners-out icon) fills the workspace;
  **Restore size** (corners in) or a double-click on the title bar gets the old size back. **×** closes it (a file window
  with unsaved editor tabs asks first).
- **⧉ (Tabs)**: **Show as a tab in** → another window puts this page in that window as a
  tab; click a tab to show it, middle-click to close it; **Own window** takes it out again.
- **Window picker** (top bar): shows the window in front and the number of open windows
  (**No windows** when none is open). Click it for a list of every open window — tabs and
  minimized windows too (marked *minimized*), the front one with a ✓. Type to filter by
  title (host, file host, database, page name; every word must match, case does not
  matter). **↑ / ↓** move, **Enter** or a click brings that window to the front (a minimized
  one comes back), **Escape** or a click outside closes the list.
- Keys (F2, F4, F5, F7, Del in a file window, Ctrl+S and the others in the editor) go to the
  window in front; click a window to bring it to the front.
- Clicking a host in the overview opens its **Host — _name_** window; Files, the editor and
  each database open as windows too. Dialogs (edit host, import, delete, update, file
  questions) open over the workspace, never as a separate window of the system.
- **Arrange** (top bar): **Tile** puts the shown windows side by side in a grid that fills
  the workspace, **Stack** cascades them from the top left one title bar apart (the front
  one stays in front), **Minimize all** sends every window to the strip, **Restore all**
  brings them back. Maximized windows are un-maximized first.
- Telepad remembers the windows of the current [workspace](#workspaces) — pages (Hosts,
  Docker / Podman, Kubernetes, Docker Swarm, Authorized keys, Host Management) and the host
  window, file windows with both folders, editor windows with their files, database
  windows with their database / schema, each with place, size, tabs, minimized /
  maximized — and opens them again on the next start and when you switch back to the
  workspace (see [What comes back](#what-comes-back)). The first start shows the Hosts
  page.

### Workspaces

Like MikroTik WinBox, Telepad keeps several **workspaces**: saved sets of windows. The
**workspace** dropdown in the top bar shows the current one; click it for the list, with a
search field on top (type to filter; **↑ / ↓**, **Enter**, **Escape** as in the window
picker):

| Entry | What it does |
|---|---|
| **&lt;none&gt;** | Closes every window. Nothing is saved while it is current, so the other workspaces stay as they were |
| **&lt;own&gt;** | The default workspace (a layout saved by an older Telepad is moved into it once) |
| a custom workspace | Its windows, as you left them. The red trash icon at the end of its row deletes it (after a question; if it was the current one, Telepad goes back to &lt;own&gt;). Only the saved set of windows goes — hosts and files are not touched |
| **Save** (foot of the list) | Saves the windows of the current workspace now. Not needed normally: every change (open, close, move, resize, tabs, minimize, maximize, Arrange) is saved automatically within a second. Not available on &lt;none&gt; |
| **Add…** (foot of the list) | A new workspace with the windows that are open now; it becomes the current one. Its name: 1–40 characters on one line, not &lt;none&gt; / &lt;own&gt;, not used yet (case does not matter) |

![The workspace list](images/workspaces.png)

Picking another workspace closes the windows of the current one and opens the windows
of the one you picked. The current workspace is remembered for the next start. The
[window picker](#window-layout) lists only the windows of the current workspace.

```mermaid
flowchart LR
    pick["Pick another workspace<br/>(or close Telepad)"] --> lost{"Unsaved, uncommitted<br/>or unapplied work?"}
    lost -- no --> go["Windows close,<br/>the picked workspace opens"]
    lost -- yes --> ask["One list: what will be lost<br/>Yes / Back"]
    ask -- Back --> stay["Stay: nothing closed,<br/>nothing reset"]
    ask -- Yes --> go
    go --> bg["Running file transfers<br/>go on in the background"]
```

![Leaving a workspace: one question lists what would be lost](images/workspace-leave.png)

In the picture, Host Management has one change that was not applied and `<none>` was picked:

- The question names the workspace you picked (here `<none>`).
- What would be lost, grouped by window (here: Host Management, 1 change not applied).
- **Yes**: drop it and switch.
- **Back** (or Escape): stay, nothing changes.

#### Before leaving: what is lost

Leaving a workspace resets its windows, so half-made changes never follow you into
another workspace where the same hosts, keys or settings may be edited again. When
something would be lost, **one question** lists it, window by window:

| Window | Listed when |
|---|---|
| File window / editor | editor tabs with unsaved text; an open New folder / Rename / Delete / Permissions dialog; a transfer waiting for your answer (overwrite question, rsync preview), which is cancelled |
| Database | grid changes not posted, structure editor changes not run, a new table or rename not done, SQL waiting for **Run**, query tabs with text, a connect form with a typed password |
| Host Management | changes not applied to either side, an open host form — the page reloads both sides when it comes back |
| Authorized keys | a pasted key, chosen servers, an add / revoke not confirmed — the form is empty when it comes back |
| Dialogs | the host editor, an import, changed Software update settings |

**Yes** drops all of it and goes to the other workspace. **Back** (or **Escape**) stays:
nothing is closed or reset, so you can save, post or apply first. Nothing is saved,
posted or applied for you. With nothing to lose, Telepad switches without asking.
Closing Telepad asks the same question; there, running file transfers are listed too,
because they stop when Telepad closes.

#### File transfers keep running

Uploads and downloads are never stopped by a workspace switch. A file window with
transfers running stays in the background: the status bar shows
"_N_ file transfer(s) running in the background", and opening the same host's files in
any workspace (or switching back) shows the window again with the transfers, their
progress and results. When the last transfer ends, the background window closes and the
status bar says so.

#### What comes back

| Window | Saved | When it comes back |
|---|---|---|
| File window | the host, both folders | connects again (SFTP, else the fallback) and lists the saved folders. A folder that is gone shows the home folder with a note |
| Editor | its files (side and path only — never the text) | each file is read again from the computer or the host. A file that is gone or unreadable shows its error in its tab |
| Database | the connection (host, container or port, engine) and the database / schema | waits until its host has been checked, finds the database again (a container's address may change) and connects with the saved user and the password from the system's password store. Without a saved password it opens on the connect form. A database that is gone is left out, with a note in the status bar |
| Host window, pages | as before | as before |

A host that was deleted from the inventory is left out (note in the status bar); one that
cannot be reached opens its windows with the usual connect error and **Retry**.
Windows of this computer come back even when the inventory has no hosts.
Passwords, file contents and keys are never written to `preference.db`.

Workspaces are kept in **`preference.db`** next to `telepad.db` (another file with
`--prefs <path>` or `TELEPAD_PREFS`), apart from the host inventory. If it cannot be opened
(read-only folder, written by a newer Telepad), Telepad still starts with &lt;own&gt; = the
Hosts page and says in the status bar that workspaces are not saved.

Status dot: green = last check succeeded, red = it failed, blue = first check running,
grey = no result yet (or not monitored). Usage bars turn yellow and red as they fill; temperatures are blue
below 70 °C, yellow from 70 °C and red from 85 °C.

**Button colours**: a button's colour says what it does. **Red** (with the trash icon)
deletes, removes, drops, revokes or overwrites something; **yellow** edits or renames;
**green** adds or creates; **amber** opens a session that can change things (SSH, RDP).
Other buttons keep the neutral look. Each theme has its own
shades (deep fills with light text in the dark theme, brighter fills in the light theme),
and in menus the same meaning shows as red / yellow / green text.

**Copy and paste**: every text field (forms, filters, the Authorized keys box, database
queries, the file window's path bars, the editor) works with the system clipboard:
Ctrl+C / Ctrl+X / Ctrl+V (Cmd on macOS), in every window.

### Tables

Every table in Telepad works the same way (#153). There are two kinds: a **simple table**
shows all its rows (Disks, Network, Ports in use, sensors, Docker containers, cluster
tables, Groups / Clusters, Host Management, Authorized keys, My keys, the database lists);
a **paged table** has the pager footer under it (the database Data grid, Log info).

**Pager footer** (#152): **Record [1 - 20] of 970** on the left; on the right **Rows per
page [20]**, then **« ‹ Page [n] of N › »** (type a page and press Enter), then the
**mode button**:

- **∞ (Switch to continuous)**: the page buttons go away, *Rows per page* becomes **Rows
  per load**, and scrolling to the bottom of the table adds the next rows (*Record [1 - 60]
  of 970*). While the rows do not fill the view, more load by themselves (up to 500 rows).
  The database grid asks the server for one more page at a time; unsaved grid edits stay.
- **Numbered list (Switch to pages)**: back to pages, from page 1.

Switching, a new filter, sort or Rows per page starts again from the first row. Each table
has its own mode (not saved); tables open with pages, or continuous when first shown in a
window narrower than 768 points. In a narrow window the footer wraps onto a second line.

- **Header:** the title row has its own colour band with a line under it, so it stands
  apart from the rows. A title that sorts lights up (accent background, white text) under
  the mouse; the sort arrow (▲ ascending, ▼ descending) sits at the **right edge** of the
  title cell, and a long title is cut with "…" before the arrow, never the arrow itself.
- **Widths** (#156): every table fills its page, as the Hosts table does, and follows each
  resize. Columns get the width their text needs, spare room goes to the long text columns,
  and on a narrow page the long columns give way first, down to their titles; after that
  the table scrolls sideways. Button columns always keep their buttons. If you drag a
  border, that column keeps its width until you double-click the border or right-click a
  title ▸ **Auto-fit columns**.
- **Sort:** click a column title: ascending, again descending, a third time back to the
  table's own order. Numbers sort by value, also with a unit (`5%` before `40%`, `980 MiB`
  before `1.5 GiB`, `5m ago` before `2h 5m ago`), addresses and names in natural order
  (`192.0.2.9` before `192.0.2.10`), empty cells always last.
- **Filter row:** a box above each column title, on a band of its own colour under the navy
  titles (a lighter blue in the light theme, a darker blue in the dark theme). Each box is as
  tall as the search box on the Groups page, with the same space around it on every side.
  Text = contains (any case), `=x` equal,
  `!x` not equal, `>x` / `<x` greater / less (numbers by value, units understood: `>50`
  finds `75%`, `>1 GiB` finds `1.5 GiB`; dates as text, `>2026-11-20`), `NULL` empty,
  `!NULL` has a value. Hover a box for the rules. The database grid applies its boxes on
  Enter (on the server); the other tables filter while you type.
- **Value list** (#170): the funnel at the right end of each filter box (blue while that
  column has a filter) opens a list of the column's values under the box, five at a time
  (scroll for more), in the table's sort order, `(empty)` for blank cells. Type in its search
  field to narrow it (contains, any case); **↑ / ↓** and **Enter**, or a click, pick a value:
  the box then holds `=value` (`NULL` for `(empty)`) and the table shows only those rows.
  **Clear filter** empties the box. **Esc** or a click outside closes the list. The list holds
  the values of the rows the *other* boxes let through, so every value gives results; at most
  500 values are listed (type in the box for others). On the database grid it lists the values
  of the rows loaded in the grid.
- **Right-click a row** for its menu: first the table's own commands (e.g. the host menu
  on the Hosts table, Edit / Set NULL / Copy value on the database grid, container actions
  on Docker tables, Revoke on Authorized keys), then for every table:
  - **Filter by *column*: *value*** puts the value of the cell you clicked into that
    column's box (long values are shortened in the menu; disabled on an empty cell);
  - **Clear All Filters** empties every box;
  - **Export as CSV…**, **Export as Excel (.xlsx)…**, **Export as PDF…** save the table
    to a file you choose (named `<table>-<date>-<time>.<ext>`, UTC);
  - **Copy as JSON** puts the rows on the clipboard as a JSON array (one object per row,
    keys = column titles).

  Exports take **every row the filters let through, in the shown order, from all pages**,
  not only the page on screen; columns that hold only buttons or icons are left out. CSV is
  UTF-8 with a BOM (Excel shows accents and symbols) and cells that look like a formula get
  a leading `'`; Excel files have a bold, frozen header with an autofilter and keep text as
  text (never a formula); the PDF is A4 (landscape when the table is wide) with the header
  on every page and page numbers. A PDF of more than 5000 rows asks first. The result (or
  the error) shows in the status bar. Right-clicking a column title offers Clear All
  Filters and the exports too.
- In the **database Data grid**, Export as CSV / Excel opens the Export dialog (all
  filtered rows from the server, #139); PDF and JSON take the rows loaded in the grid.

![The value list of the Group column: search, Clear filter and the values](images/table-values.png)

![After picking Data: the box holds =Data, the funnel is blue, three hosts are left](images/table-filtered.png)

## Theme

**☰ → Theme** switches between **System** (follows the Windows / macOS / desktop
setting, the default), **Light** and **Dark**. The choice is saved in the database. The light
theme uses a blue-grey (slate) background, sidebar and top bar behind white windows with a
border, and blue-grey buttons and input boxes, so every layer stands apart (#167). Both themes
share one navy blue with white text (#218) for the table headers, the title bar of the window
in front (windows behind keep a light title bar), the shown page's button in the sidebar,
the shown tab of a tab bar and the pager buttons under paged tables. Tabs (Authorized keys,
the database window, query and result tabs, a file window's Transfers / History, the Stack
page, the editor's files) have rounded top corners and stand on a navy line; tabs that are not
shown are light blue in the light theme and dark blue in the dark theme, so a tab never looks
like a button (#225). The dark theme also uses dark blue for the selection;
the light theme keeps a light blue selection with dark text. Text is near white in the dark theme and near black in the light one;
secondary text (hints, "updated … ago", notes, status lines) is a lighter / darker grey that
still meets a 4.5 : 1 contrast on every background (#181).

![The Hosts page in the light theme](images/hosts-light.png)

## Hosts

The hosts are on the **Hosts** page (table or cards, below). Click a host there to open its
window; right-click for its menu (Open SSH / RDP, Files, databases, Pause updates, Group,
Cluster, Edit, Clone, Delete, then the table's Filter by / exports).

![The right-click menu of a host](images/host-menu.png)

**Reorder hosts:** drag a host by its **⋮⋮** handle in the overview table and drop it on the
upper or lower half of another host; a line shows where it will land. The order is saved in
`telepad.db` at once, used by the table, cards and the generated ssh config, and kept after a
restart. The handles are hidden while the search box has text or a column is sorted.

## Overview

Click **Hosts** in the sidebar to see every host at once. The page header has the
**search box** (filters by host name, address, OS or container name) and the **View** switch:
**Table** or **Cards**; the choice is remembered. The **Group** and **Cluster** boxes (both on
by default) show those columns in the table; they last until Telepad closes. To list hosts by
group or cluster, click the **Group** or **Cluster** column title (A to Z, again Z to A, a
third time back to inventory order; hosts without one stay last), or pick it under **Sort by**
in the cards view (#157).

![The Hosts page as a table (dark theme)](images/hosts-dark.png)

## Groups and clusters

Hosts can be put into **groups** (e.g. *Office*, *Lab*) and, separately, **clusters**
(e.g. *Web*, *Storage*). Both are optional: a host is in at most one group and at most one
cluster, and the two do not depend on each other — one host can be in group *Office* and
cluster *Web* while another is in group *Lab* and the same cluster *Web*. These clusters are
your own labels; the [Kubernetes and Docker Swarm](#kubernetes-and-docker-swarm) pages show
the clusters Telepad finds on the hosts and do not change.

![Groups: name, description, hosts, down, flags, and the row buttons](images/groups.png)

**Groups** and **Clusters** (sidebar, below My Computer) list them with their description and
how many hosts each has, how many are down and how many have flags. The last row, **Ungrouped**
/ **No cluster**, holds the hosts without one; it is fixed (no rename, no delete).

| Control | What it does |
|---|---|
| Search box | Filters by name or description |
| **Add group… / Add cluster…** | Name (one line, up to 64 characters, unique ignoring case; *Ungrouped* / *No cluster* are reserved) and an optional description |
| **⋮⋮** (drag) | Drag a group / cluster by its handle and drop it on the upper or lower half of another row; a line shows where it lands (#160). The order is saved at once and used by the list and the menus. Ungrouped / No cluster has no handle and stays last. The handles are hidden while the search box, a filter box or a column sort is active (a hint says so) |
| **⌃ / ⌄** | Moves it one place up or down (the same order; for the keyboard) |
| **Edit** | Rename or change the description; its hosts move along, and an open page follows the new name |
| **Delete** | Asks first; the hosts stay in Telepad without that group / cluster |
| Click a row | Opens **Hosts - [name]** |

**Hosts - [name]** is the Hosts page for that group or cluster only: search, Table / Cards,
sort, flags, a click opens the host, right-click for its menu. A group page shows each host's
**Cluster**, a cluster page its **Group**; click it to open that page (#163). **Back** (#169):
the **←** before the window title, or a click on the title itself, brings the page it was
opened from to the front — **Groups** / **Clusters**, **Hosts**, or the other Hosts - [name]
page — and opens Groups / Clusters when that page is closed or the page came back with the
workspace. The Hosts - [name] window stays open. **Add hosts…** lists the other hosts with their
current group / cluster: tick some and **Add** moves them here. These pages come back with the
[workspace](#workspaces) (saved as group:<name> / cluster:<name>).

![Hosts - Data: the hosts of one group, with ← Back, Add hosts… and the group's description](images/group-hosts.png)

Other ways to set a host's group or cluster: right-click a host ▸ **Group: …** / **Cluster: …**
(pick one, or *Ungrouped* / *No cluster* to take it out), or the **Group** / **Cluster** lists
in the host editor. Changing it reads nothing from the host again. Cards show the group and
cluster under the address.

**Columns of the Groups / Clusters table**

| Column | Shows |
|---|---|
| Group / Cluster | the name; the drag handle on the left |
| Description | what you typed (optional) |
| Hosts | how many hosts are in it |
| Down | how many of them failed their last check (red when not 0) |
| Flags | how many of them have a maintenance flag (end of life, reboot, updates, cluster problem) |
| (buttons) | **⌃ / ⌄**, **Edit**, **Delete**; *fixed* on Ungrouped / No cluster |

**An example.** Six web, database and CI machines: groups *Web*, *Data* and *CI* say what each
machine is for (and who looks after it), clusters *shop-prod* and *ci-lab* say which machines
work together. *db-01* is in group *Data* and cluster *shop-prod*; *backup-01* is in group
*Data* and no cluster. Then:

- **Groups ▸ Data** opens *Hosts - Data* with db-01, backup-01 and legacy-01; its Down column
  says at a glance that one of them is down.
- On the Hosts page, the Group column's value list (the funnel, [Tables](#tables)) or `=Web` in
  its filter box shows one group without leaving the page; `>0` under Down on the Groups page
  lists the groups with a problem.
- The Docker / Podman, Docker Swarm and Kubernetes pages are not split by group: they show what
  runs on the hosts, whatever their labels.

**Where they are kept.** Groups and clusters are saved in `telepad.db` (with their description
and order) and travel with the hosts:

- **Export** (JSON) writes them with the hosts; **Import** (JSON) brings them back.
- In an OpenSSH config (export, Host Management, first-run import) a host's group and cluster
  are comment lines above its `Host` line, which `ssh` ignores:

  ```
  # VM 03
  # Shop database
  # telepad: group Data
  # telepad: cluster shop-prod
  Host db-01
    HostName 192.0.2.13
  ```

  Host Management lists a different group / cluster as a difference (**Group**, **Cluster**)
  like any other field.
- A group or cluster that no host uses any more stays in the list until you delete it.

## Portainers

**Portainers** (sidebar, #171) lists the Portainer servers you registered and opens one page
per server with its **environments**, **stacks** and the **containers** of a stack. Reading
happens when a page opens and on **Refresh**. Changes (#173) — start / stop / delete a stack,
edit and update a stack, start / stop / kill / restart / pause / resume / remove a container —
go through the Portainer API with *your* token, only after you click them (and confirm the risky
ones), so Portainer's own permissions and activity log apply. Each change is also written to
`history.db` (kind *portainer*: what, which stack / container, result; never a variable value
or the token).

How it connects: Telepad opens an SSH tunnel (`ssh -N -L`) to the host Portainer runs on — the
host's normal Telepad login — and talks to `127.0.0.1:<port>` there, like the database browser.
No Portainer port is reached over the network. It logs in with a Portainer **API access
token** (Portainer 2.11 or later: *My account ▸ Access tokens ▸ Add access token*), kept in the
OS password store (Windows Credential Manager, macOS Keychain, Linux Secret Service) under
"Telepad Portainer" — never in `telepad.db`, an export or the logs.

**Setting up a Portainer, step by step**

1. In Portainer: *My account ▸ Access tokens ▸ Add access token*, give it a description
   (e.g. *telepad*) and copy the token (`ptr_…`; Portainer shows it once). The token acts as
   your Portainer user: Telepad can do exactly what that user may do.
2. In Telepad: **Portainers ▸ Add Portainer…**. Give it a name, pick the **Host** it runs on
   (hosts that run a `portainer/portainer` container are listed first with their port), check
   **Port** and **HTTPS** (9443 with HTTPS is Portainer's default; 9000 without), paste the
   token.
3. **Test** reads Portainer through the tunnel with these settings and shows its version and
   how many environments and stacks it has, without saving anything. Fix the port or token
   until it says OK, then **Save**.

![The Portainer form (Edit): name, host, port, HTTPS, the token kept, and a successful Test](images/portainer-add.png)

**Portainers page**

| Column / control | What it shows / does |
|---|---|
| **Add Portainer…** | Name (one line, up to 64 characters, unique ignoring case), **Host** (hosts that run a `portainer/portainer` container are listed first with their published port, e.g. *web1 · Portainer on 9443 (https)*), **Port** on that host, **HTTPS** and the **API token** (hidden as you type). **Test** reads it with these settings without saving; **Save** stores it (a new Portainer needs a token; *Saving…* while the token goes to the password store, the window stays usable) |
| **Refresh all** | Reads every Portainer again |
| Name, Host, Port | As registered (port with http / https) |
| Version, Environments, Stacks | From the last good read |
| Status | *OK*, *reading…*, *not read yet*, *no token*, *unreachable*, *token rejected*, *certificate changed*, *too old*; hover an error for the full message |
| Last checked | When it was last read |
| **⟳ / Edit / Delete** | Read again; change it (leave the token empty to keep the saved one; a rename keeps the token); delete asks first and also removes the saved token. Nothing changes in Portainer |
| Click a row | Opens **Portainer - [name]**; right-click for Open, Open in Portainer, Refresh, Edit, Delete |

Each Portainer is read when the Portainers page or its own page opens and on **Refresh**; there
is no background polling.

![The Portainers page: one Portainer, read OK](images/portainers.png)

**HTTPS certificate.** Portainer's certificate is usually self-signed. Telepad trusts it on the
first read and remembers its SHA-256 fingerprint (like SSH's first connect). If Portainer later
shows a different certificate, the read is refused with *The HTTPS certificate changed (was …,
now …)* and an **Accept new certificate** button; accept it only if you know why it changed (a
renewed certificate). Changing a Portainer's host, port or HTTPS forgets the fingerprint.

**Portainer - [name]** (one page per Portainer, several can be open; an open one comes to the
front; they come back with the [workspace](#workspaces) as portainer:<name>):

![Portainer - Shop lab: its environment and the stacks in it](images/portainer-page.png)

- The header: **Refresh**, **Open in Portainer** (its web UI at the host's address), host,
  port, Portainer version and when it was read. An error shows above the tables, with **Edit…**
  for a missing / rejected token; the last good read stays on screen.
- **Environments**: name, type (Docker, Docker agent, Docker Edge, Kubernetes, Kubernetes
  agent / Edge, Azure ACI), URL, status (up / down), stacks, containers (running / total) and
  the **Telepad host** it runs on (the Portainer's own host for its local socket, else the host
  whose address or alias is in the URL, or whose alias is the environment's name); click the
  host for its page. The browser button opens the environment in Portainer. Click a row to list
  its stacks below.
- **Stacks** of that environment: name, type (Compose, Swarm, Kubernetes), status (active /
  inactive / *deploying* while Portainer deploys it / *error*), created / updated (UTC) and who
  created it. Buttons per stack (#173):

  | Button | What it does |
  |---|---|
  | **Edit** (yellow) | Opens the stack's page on its Editor tab (below) |
  | **Start** (green, inactive stacks) / **Stop** (amber, active stacks) | Asks "Start / Stop stack X on environment Y?" first; Start deploys it again (`docker compose up`); Stop takes it down: its containers are stopped and removed, its files, variables and named volumes stay |
  | **Delete** (red) | Asks first and needs the stack name typed. Portainer removes the stack's containers and networks and its files; Telepad sends no volume option, so Portainer's own default for volumes applies. Cannot be undone |
  | browser button | Opens the stack in Portainer |
  | host button | The host page of the Telepad host it runs on (its Docker table), when Telepad sees the stack's containers there |

  Kubernetes and Edge stacks show "changed in Portainer" instead of the buttons; a stack being
  deployed shows a spinner. After an action the page reads Portainer again; while it runs the
  stack and container buttons are disabled and the action shows next to the Stacks title.
  Portainer's own message is shown when it refuses (e.g. *403* for a user without the right
  role, *409 Stack deployment is already in progress*).
- **Stack page** (#176): **double-click** a stack (or right-click ▸ **Open stack**) to open its
  page, "Stack - [name]", one per stack (opening it again brings it to the front). Its header
  shows the status, type, environment and the Telepad host it runs on (a link to its host page),
  with **Start** / **Stop**, **Delete…**, **Refresh** and **Open in Portainer** (the same
  confirmations as above; a deleted stack's page closes). Two tabs:
  - **Containers** (first): the stack's containers (Docker's list through Portainer, by the
    compose project / swarm stack label): name, image, state, status, ports and the actions that
    fit the state — **Start**, **Stop**, **Restart**, **Pause**, **Resume** run at once; **Kill**
    and **Remove** ask first (Remove can also remove the container's anonymous volumes, off by
    default). Swarm service tasks have no container actions (scale or update the service in
    Portainer). They are read when the page opens, on **Refresh** and after every action.

    ![The Stack page, Containers tab](images/stack-containers.png)

    ![Kill asks first; Remove too](images/stack-confirm.png)
  - **Editor**: the stack editor below (**Edit** on the Portainers page opens this tab). Switching
    tabs keeps unsaved edits (the tab shows ● then).
- **Stack editor** (the Stack page's **Editor** tab): the
  `docker-compose.yml` in Telepad's own text editor (the one of the file windows, see
  [Editor](#editor)): YAML colours, line numbers, the current line, Tab / Shift+Tab indent,
  **Find**, **Replace**, **Go to line**, next / previous match with the keys of the chosen
  [shortcut style](#editor) (VS Code: Ctrl+F, Ctrl+H, Ctrl+G, F3 / Shift+F3), Esc closes the bar. **Variables (n)…** opens the stack's variables on their
  own page (below). **Re-pull image and redeploy** and **Prune services** are Portainer's update
  options.

  ![The Stack page, Editor tab: the compose file, Variables, Update the stack…](images/stack-editor.png)
- **Variables** page ("Variables - [name]", from the editor's **Variables (n)…**): one row per
  variable, name and value (values hidden unless **Show values** is ticked); **Add variable**,
  ✕ removes one. **Import .env file…** reads `NAME=value` lines from a file you pick (up to
  1 MiB); **Paste…** takes the same lines pasted into a box. Blank lines and `#` comments are
  skipped, `export ` is allowed, values in '…' are kept as written and in "…" may use `\n`,
  `\t`, `\"`; an unquoted value ends at ` #`. A name that is already there gets the new value,
  new names are added; the page says how many were added / changed. A bad line (no `=`, a name
  with spaces) takes nothing and names the line. **Compose file** goes back to the editor. The
  variables are sent with the editor's **Update the stack**; closing the page keeps the edits,
  closing the editor closes the page.

  ![The Variables page: values hidden until Show values](images/stack-variables.png)

  **Update the stack…** first checks the names (no spaces or `=`, no duplicates) and shows a
  review: whether the compose file changed (with its line diff) and which variables were added
  (+), changed (~) or removed (−) — names only. **Update the stack** then sends it and Portainer redeploys the stack (`docker compose up`): containers
  whose settings changed are recreated, and a service that waits for an unhealthy one may stay
  *Created* until that one is healthy (start it from the Containers list). Portainer
  deploys it in the background (the stack shows *deploying*; updating again before that ends
  gives 409). If someone changed the stack in Portainer since you opened it, nothing is sent
  and the editor says so: **Reload** (drop your edits) or **Overwrite** (send yours anyway).
  **Reload** in the header loads it again at any time. Closing with unsaved edits asks
  **Discard** / **Keep editing**. Git-based stacks are shown read-only with a note: edit and
  redeploy them in Portainer. Stack variable values are read only for the editor and are
  never logged.

  ![The review before Update the stack: what changed, and Portainer's redeploy warning](images/stack-review.png)

**What Telepad can change in Portainer** (everything else is read-only):

| You click | Telepad sends (with your token, through the tunnel) | Asks first | Logged in `history.db` |
|---|---|---|---|
| Stack **Start** / **Stop** | `POST /api/stacks/{id}/start` / `stop` | yes | yes |
| Stack **Delete** | `DELETE /api/stacks/{id}` | yes, type the stack name | yes |
| **Update the stack** | `PUT /api/stacks/{id}` (compose file, variables, Re-pull, Prune) | review screen; stops if the stack changed since you opened it | yes (variable names only) |
| Container **Start** / **Stop** / **Restart** / **Pause** / **Resume** | `POST …/docker/containers/{id}/start` … through Portainer's Docker proxy | no | yes |
| Container **Kill** / **Remove** | `POST …/kill` / `DELETE …/containers/{id}` | yes (Remove: anonymous volumes off by default) | yes |

Reads are `GET` only: `/api/status`, `/api/endpoints`, `/api/stacks`, a stack and its file,
and the containers of a stack. Portainer's own roles apply: a user who may not change a stack
gets Portainer's *403*, shown as it is.

**Status messages**

| Status | What to do |
|---|---|
| *no token* | **Edit** and paste a token (a token in the password store went missing, e.g. a new Windows profile) |
| *unreachable* | the host is down, the port or HTTPS setting is wrong, or Portainer is not running; hover for ssh's or Portainer's message |
| *token rejected* | the token was deleted or expired in Portainer: make a new one and **Edit** |
| *certificate changed* | Portainer shows another certificate than the one pinned: **Accept new certificate** only if you know it was renewed |
| *too old* | Portainer before 2.11 has no access tokens: upgrade Portainer |

Both tables have the usual sort, filter row, value lists and exports ([Tables](#tables)).
Registered Portainers (without tokens) are part of the JSON export / import; they follow a
host's rename and go when their host is deleted.

### Docker / Podman

**Docker / Podman** (below **Hosts**) lists the containers of every host
grouped by stack (the compose project name), stacks A–Z, then **Standalone containers**;
hosts that run Podman are marked **(podman)**. A
stack running on several hosts appears once; inside it, each host has its own line with a
link to the host, how the stack is managed (docker compose folder or Portainer stack) and
the same **Compose** menu / **Open in Portainer** button as on the host page. Each container
shows image, status, container IPs and published ports, and its **☰** menu has the usual
[Docker actions](#docker-actions). Click a stack name to fold it. The search box filters by
stack, container, image or host.

![Docker / Podman: stacks across hosts, Portainer stacks with Open stack, compose stacks with the Compose menu](images/docker.png)

The header counts stacks, containers, running containers and hosts with Docker or Podman. Each
stack line says how it is managed, which decides what you can do with it:

| Stack line says | Managed by | What Telepad offers |
|---|---|---|
| *docker compose in /path (file)* | a compose project on that host | the **Compose** menu (Logs, Up, Restart, Stop, Down) and each container's ☰ — all in a terminal that shows the command first |
| *Portainer stack #n* | a Portainer | **Open stack** (its Stack page, through your registered Portainer) and **Open in Portainer**; the terminal actions are off, so Portainer stays the one that manages it |
| *Standalone containers* | nothing (`docker run`) | each container's ☰ |

### Kubernetes and Docker Swarm

**Kubernetes** and **Docker Swarm** in the sidebar list every cluster Telepad found on your
hosts, once each even when several managers report it, with the hosts it was reached from
(click one to open it). Each cluster shows the same panel as its host window: nodes,
workloads / services and stacks, problems in red, and the confirmed actions of
[Swarm and Kubernetes](#swarm-and-kubernetes). When no host reported a cluster the page
says so ("No Kubernetes cluster found on your hosts"). Nothing new runs on the hosts: the
pages use what the regular refresh collected.

![Docker Swarm: the manager it was reached from, nodes, services with replicas and ports, stacks](images/swarm.png)

**What a host needs to show a cluster**

- **Docker Swarm**: the host is a swarm **manager** and its login can run `docker` (directly,
  or with `sudo -n` when a sudoers rule allows it without a password). A worker shows only
  its role.
- **Kubernetes**: `kubectl`, `k3s kubectl` or `microk8s kubectl` works for the login with
  its own kubeconfig (or through `sudo -n`). Telepad reads nodes, deployments, statefulsets,
  daemonsets and pods with `get … -o json` — read-only.
- Both are read in the 6-hourly tier with addresses and ports (see
  [Update Strategy](#update-strategy)); **Refresh** on a host reads it now.

**Reading the Swarm page**: *Reached from* names the manager(s) that reported the cluster.
**Nodes** shows status (*Ready* / *Down*), availability (*Active* / *Pause* / *Drain*), manager
status (*Leader* / *Reachable*) and engine version. **Services** shows the stack a service
belongs to, its mode, replicas running / wanted (green when complete, red when not), image and
published ports. **Stacks** lists the stacks and how many services each has. A missing replica
or a node that is down also raises the red **cluster** flag on the Hosts page.

**Reading the Kubernetes page**: nodes and whether they are ready; deployments, statefulsets
and daemonsets with ready / wanted pods; and problem pods (not running, waiting for a reason
such as `CrashLoopBackOff` or `ImagePullBackOff`, or restarted 5 times or more) with their
namespace and reason.

### Table

One row per host: **Host**, **Description**, **Address**, **OS**, **Flags**, **CPU**, **Memory**,
**Fullest disk**, **Temp** (hottest sensor), **Docker** (running/total containers) and
**Updated** (age of the data), and **Group** / **Cluster** when shown. The row under the mouse
is highlighted. Click a row (or the host name) to open its host window. A host's **Group** or
**Cluster** is a link (#163): a click opens **Hosts - [that group / cluster]** (or brings it
to the front); an empty Group / Cluster cell opens the host like the rest of the row. **Right-click** a row (or a card) for the host menu:
**Open SSH** (or **Open RDP**, amber), **Files** (yellow, the host's file window), the
**databases** Telepad found on the host and in its containers (MariaDB / MySQL / PostgreSQL),
then **Open host window**, **Edit**, **Clone** and **Delete…**.

**Column widths are automatic** and follow the page: open, resize, maximize or restore the
Hosts window (or collapse the page sidebar) and the columns fit again at once. Each column
gets what its values need; spare width goes to **Description**, **OS**, **Flags** and
**Docker**, so **Updated** stays as narrow as its text. When the page is too narrow, the long
text columns (Description, Docker, OS, Address, and Group / Cluster when shown) give way
first, then the bars (CPU, Memory, Fullest disk, Temp), and Host, Flags and Updated last; at
the minimum widths the table scrolls sideways. Flags use the normal text size; when a row's
flags do not fit, they show as their coloured icons only (never cut off) and hovering the cell
lists them all.

In inventory order (no column sorted, no search) each row has a **⋮⋮** handle in the first
column: drag it to reorder hosts. While a column is sorted or the
search box has text, the handles are hidden and a hint above the table says what to clear.

- **Sort:** click a column header. Numbers start with the highest (busiest CPU, fullest
  disk, hottest, most containers, most recently updated), text columns from A to Z; the
  arrow next to the header shows the direction. Click again to reverse, a third time to
  return to the inventory order. The unlabelled first column sorts by status (down hosts
  first). Addresses sort numerically (`10.0.0.9` before `10.0.0.10`), and hosts without a
  value for the column (no data yet, or unreachable) always stay at the bottom.
- **Resize:** drag the border between two column headers: that column keeps the width you
  gave it and the others make room. **Double-click** the border to put that column back to
  automatic; **right-click** a header ▸ **Auto-fit columns** puts all of them back. Widths you
  set last until Telepad closes. Text that does not fit is cut with "…"; hover over it to
  read all of it. Sortable headers show a hand
  cursor; a click right on a border never sorts.
- **Down hosts:** the OS column says in a word or two why the last check failed, and the column
  never gets too narrow for it; the OS from the last good read follows if there is room. Hover
  over it for the whole message, which the host page shows too. The filter box of the column finds both (`key refused`, `known_hosts`).

  | Label | Meaning |
  |---|---|
  | *unreachable* | no ping reply and the SSH (or RDP) port is closed, the connection was refused, there is no route, or the host name is not known |
  | *timed out* | the host is up, but SSH did not answer or the check took too long |
  | *key refused* | the host did not accept the key, or ssh ignores a key file that other users can read |
  | *host key changed* | the host key is not the one in `known_hosts`: check that it is the right machine |
  | *no shell* | the login worked, but the account cannot run Telepad's script (no `sh`, a restricted account) |
  | *too much output* | the host printed more than 64 MiB, far more than any real answer; Telepad stopped reading. Look at what its login prints (`.profile`, `.bashrc`) |
  | *read failed* | anything else, e.g. no common SSH algorithm with an old host |

  ![Down hosts in a narrow window: key refused and unreachable in the OS column](images/hosts-down.png)
- The header row stays in place while you scroll; when the columns are wider than the
  window, scroll sideways.
- **Filter row and menu:** the boxes above the titles narrow the hosts by column (e.g.
  `>80%` under CPU, `down` under the status column); the right-click menu ends with
  Filter by, Clear All Filters, Export (CSV / Excel / PDF) and Copy as JSON — see
  [Tables](#tables). Rows cannot be dragged while a box has text.

The search box (in the Hosts and Docker / Podman page headers) filters both pages by host
name, address, OS or container name.

### Cards

One card per host, wrapping to the window width, every card the same height (#157). Click
anywhere on a card for the host page, right-click it for the host menu. A card shows status,
OS logo, alias, address and description, its group and cluster (when it has them; links
that open Hosts - [name], #163), OS, CPU / RAM / fullest-disk bars, hottest
temperature, Docker summary, how long ago it was checked, and an **SSH** / **RDP** button.
Unreachable hosts show their error instead of the bars. The search box filters the cards;
**Sort by** picks the order (the same columns as the table, including Group and Cluster, or
inventory order) and the arrow button next to it reverses it.

![The Hosts page as cards](images/hosts-cards.png)

### Maintenance flags

The **Flags** column, the cards and the host's **Maintenance**
section show what needs doing on a host (hover for details):

| Flag | Meaning | Source on the host (read-only, offline) |
|---|---|---|
| red **EOL** | the OS release is past its vendor's end of support: no more security fixes | `/etc/os-release` `ID` + `VERSION_ID` against Telepad's built-in table |
| yellow **EOL 75d** | support ends within 6 months | same |
| yellow **reboot** | a reboot is pending (with the packages that asked for it) | `/var/run/reboot-required`, `needs-restarting -r`, or the running kernel older than the newest installed one |
| **⬇ 12 (3 sec)** | 12 package updates waiting, 3 of them security updates (red when there are security updates) | `apt-check` / `apt-get -s`, `dnf` / `yum check-update --cacheonly`, `apk` |
| red **cert 5d** | a TLS certificate expires in 5 days (or another certificate check, see [Certificates](#certificates)); amber at Warn | the certificate read (read-only) |
| red **security 3** | 3 security findings that are a Fail and not accepted (yellow: an audit result that stopped arriving); hover for the first one, see [Security](#security-findings-read-access-iocs-hunt) | the security read (read-only) |

Update counts come from the host's local package cache, so they are only as fresh as the
host's last `apt update` / `dnf makecache`. Releases not in the table show "unknown"
support. Sort by **Flags** to see the most urgent hosts first.

## Container management at a glance

Telepad changes containers in two ways, depending on who manages them. Nothing is ever changed
by a refresh or in the background.

| Where | Through | For | Confirmation |
|---|---|---|---|
| Host page and Docker / Podman page: container ☰, **Compose** menu | a terminal on the host (`docker` / `docker compose`, `sudo` asks there if needed) | compose stacks and standalone containers | the terminal prints the command and waits for Enter; Kill / Remove / Down need `yes` |
| Swarm / Kubernetes ☰ | a terminal on the manager | services, nodes, stacks, workloads | the same |
| Stack page (Portainers) | the Portainer API with your token | stacks deployed by Portainer and their containers | Start / Stop / Delete / Kill / Remove ask in Telepad; Update shows a review |

A Portainer stack is never changed from the terminal menus (that would bypass Portainer and
confuse its view of the stack); a compose stack outside Portainer is never sent to
Portainer. See [Docker actions](#docker-actions), [Swarm and Kubernetes](#swarm-and-kubernetes)
and [Portainers](#portainers).

## My Computer

**My Computer** (at the top of the page sidebar, above **Hosts**) is the host page of the
computer Telepad runs on. It needs no SSH and is not in the inventory, so it is never
exported, imported or written into `telepad.ssh_config`. It shows the same sections as a
[host](#host-detail): **System**, **Maintenance**, **Usage**, **Disks**, **Network**,
**Ports in use** (right after Network here), **Sensors** and **Docker**; on Windows also
**Installed applications** and **Windows features**. A section this computer cannot fill says so.

- It is read when the page opens and then at the **live** interval of the
  [Update Strategy](#update-strategy) while the page stays open (not while everything is
  paused); **Refresh** reads it now. Reading is read-only and needs no administrator
  rights: on Windows from the system, `netstat -ano` (listening ports and their program),
  `reg query` (reboot pending, firewall, SmartScreen, installed programs), WMI (Microsoft
  Defender and Windows Security Center), Windows Update's local cache and the `docker` /
  `podman` command; on Linux and macOS the same script that runs on hosts, run locally.
  Windows Update and the installed programs are read on the first read, at the **slow**
  interval and on **Refresh**; the rest at the live interval.
- On Windows, **Maintenance** also shows (#211):

  | Row | What it shows | Read from |
  |---|---|---|
  | **Windows Update** | *up to date* or *n pending*, and *last installed* (date of the last successful update install) | Windows Update's **local cache** (offline search): Telepad never starts a scan, download or install and never contacts Microsoft, so the count is as fresh as Windows' own last check |
  | **Antivirus update** | the active antivirus, its definition version and when they were updated; amber *out of date* when the product says so or they are older than 7 days | Microsoft Defender's status (`MSFT_MpComputerStatus`); another antivirus from Windows Security Center |
  | **Virus & threat protection** | **On** when an antivirus has real-time protection on, else **Off** (red) | the same |
  | **Firewall & network protection** | **On** when the Domain, Private and Public profiles are all on (or another firewall registered with Windows Security is on); else *Off for* the profiles that are off | the firewall profiles in the registry, Group Policy first |
  | **App & browser control** | **On** / **Off** of SmartScreen for apps and files | the registry: the Group Policy `EnableSmartScreen` wins over the setting; not set = on (Windows' default) |

  Anything off or old definitions also show as a **security** flag next to the computer's
  name (red when protection is off, amber for old definitions; hover for what).

  ![My Computer's Maintenance on Windows: Windows Update, antivirus and Windows Security](images/my-computer-security.png)

- On Windows, **Installed applications** lists the desktop programs Windows knows (as in
  Settings ▸ Apps, without Microsoft Store apps): **Application Name**, **Version**,
  **Developer**, **Installed** (the date the program recorded) and **Size** (as the program
  reports it; often empty). They come from the Uninstall keys of the registry (all users,
  32-bit programs and your own); system components and updates are left out and a program
  listed twice is shown once. Like every table it sorts, filters and exports (right-click).
  A name with characters outside the console's code page may show `�`.

  The red bin at the end of a row (or right-click ▸ **Uninstall…**) removes a program with
  **its own uninstaller**: Telepad reads the uninstall command from the registry again and shows
  it with the program's name, version and developer; nothing starts before **Start uninstaller**
  (**Cancel** and Esc leave everything as it is). The uninstaller opens its own windows, and
  Windows asks for administrator rights if it needs them; Telepad itself never runs as
  administrator, never uninstalls silently and cannot undo it.

  ![The question before an uninstaller starts, with its exact command](images/my-computer-uninstall.png)

  | You see | It means |
  |---|---|
  | a turning circle in the row | its uninstaller is running; the same program cannot be started twice |
  | *… was removed* | it is gone from the list Windows keeps |
  | *… is still installed; Telepad looks again for 5 minutes* | the uninstaller ended and the program is still listed: it goes on in the background, or you cancelled it |
  | *… did not start: Windows was not given administrator rights* | you answered No to Windows' question |
  | a grey bin | it cannot be removed from here; hover for the reason: no uninstaller, marked as not removable, or a command that is not a program (use Windows' **Installed apps**) |

  Each removal is written to `history.db` (kind *computer*). Microsoft Store apps, files a program
  leaves behind and programs of other computers are not covered.
- On Windows, **Windows features** lists the optional parts of Windows (Hyper-V, Windows Subsystem
  for Linux, Telnet Client, …) with their **State**: *On*, *Off*, *Removed from disk* (off, and
  its files are gone) or *Unknown*. They are read from WMI with the installed programs, without
  administrator rights. A feature that is on and better off (SMB 1.0, Telnet and TFTP clients,
  PowerShell 2.0) has a **Note** saying why; it is a hint, not an alarm.

  Tick a box to turn a feature on, untick it to turn it off. Telepad first shows the exact command:

  ![The question before a Windows feature is turned off](images/my-computer-feature.png)

  - Only that command (`dism`, part of Windows) runs as administrator, and Windows asks you for it;
    its progress is in a black window that closes by itself.
  - Turning a feature on also turns on what it needs; turning one off also turns off what needs it.
    Its files stay on the disk. A feature *Removed from disk* is downloaded by Windows.
  - One change at a time. When it ends, the features are read again, and the line above the table
    says what is true now, including other features that changed.
  - *Restart Windows to finish the changes*: Telepad never restarts Windows.
  - *… did not work*: the reason, or dism's error number and where its log is.

  Every change is written to `history.db` (kind *computer*). **Open Windows Features…** opens
  Windows' own dialog; the list is read again when you close it.

  ![Windows features: the state of each, and a note where one is better off](images/my-computer-features.png)

  ![Installed applications, filtered to one developer: two can be removed, one cannot](images/my-computer-apps.png)
- On Windows, **Sensors** shows an NVIDIA graphics card's temperature, fan and power
  (`nvidia-smi`, part of the NVIDIA driver) and the board's thermal zone when it has one.
  CPU and board temperatures sit behind the hardware, where only a kernel driver can read
  them; Telepad installs no driver, so many desktop PCs show only the graphics card (running
  Telepad as administrator does not change that) and the section says why. See
  [Sensors on each computer](#sensors-on-each-computer).
- **Graphics** lists every graphics adapter, also integrated ones (see
  [Graphics](#graphics-vram-load-driver)).
- **Open Terminal** opens a shell of this computer in a new terminal window, in your home
  folder (Windows Terminal, else PowerShell; Terminal on macOS; the first terminal
  emulator found on Linux).
- **Open files…** opens a [file window](#files-upload--download--manage--edit) with
  **This computer** on both sides: two folders of this computer side by side, copied
  with **Copy to right** / **Copy to left**, F5 or drag and drop, with the same overwrite
  question, progress and history as for a host.
- **Open MariaDB / MySQL :3306**, **Open PostgreSQL :5432** appear when a database server
  listens on this computer; a database container that publishes its port here gets a
  database button in its row. They open the [database browser](#database-browser-mariadb--mysql--postgresql)
  on `127.0.0.1` directly, without SSH. A server that listens only on another address (or
  only on `::1`) is not offered.
- There is no **Copy ssh command**, **Edit**, **Clone**, **Delete**, **Log info** or
  Docker action on this page.

## Host detail

The header shows the status, OS logo, alias and `user@address`. Below it are the buttons
**Open SSH** / **Open RDP**, **Open files…** (see [Files](#files-upload--download--manage--edit)),
**Copy ssh command**, **Refresh**, then **Edit**, **Clone** and **Delete**, the database
buttons (**Open MariaDB / MySQL :3306** …, see [Database browser](#database-browser-mariadb--mysql--postgresql))
and **Log info** (SSH hosts, see [Log info](#log-info-ssh-logins)). On a narrow window the buttons (and the top bar) wrap onto a second line instead
of being cut off. Below that:

![A host page: header buttons, System, Maintenance, Usage](images/host-page.png)

![Further down: Docker stacks and the ports in use with the container behind each port](images/host-docker.png)

- **System**: OS, kernel, architecture, uptime, CPU model and cores, load average. A Mac with an
  Apple processor also says which cores it has, e.g. *Apple M2 Pro (12 cores: 8 performance +
  4 efficiency)*. **—** means the host did not report the value (the tooltip says so); a long
  value that is cut is whole in its tooltip.
- **Usage**: CPU, Memory and Swap bars.
- **Disks**: every mount with size, used and free space.
- **Network**: interfaces and their IP addresses.
- **Graphics**: each graphics card with its driver, VRAM, VRAM used, load and power (see
  [Graphics](#graphics-vram-load-driver)); not shown when the host has none.
- **Sensors**: temperatures, fan speeds (RPM, or % for graphics cards) and graphics card
  power. Fans spin faster in the drawing the faster they run. When readings are missing, a
  line under the title says why (for example *not available on macOS*). On a physical server
  whose BMC is not readable yet, **Set up BMC access…** appears (see
  [Fan speeds and BMC temperatures](#fan-speeds-and-bmc-temperatures-ipmi)); what each kind
  of computer shows is in [Sensors on each computer](#sensors-on-each-computer).
- Under the description: when the OS / CPU facts and the addresses / ports / updates were
  last read (see [Refreshing](#refreshing)).
- **Docker**: runtime version, management (for example a Portainer agent), compose
  stacks with their folder and file, and every container with image, state, container
  IP per network and published ports. See [Docker actions](#docker-actions).
- **Ports in use**: every listening port with the container or process that owns it
  (the process only when the login user may see it); **nginx only** narrows the list to
  the ports nginx serves.

## Log info (SSH logins)

**Log info** in a host's header opens a page (one per host, it comes back with the
[workspace](#workspaces)) listing who logged in to that host over SSH: when, as which user,
from which address, how (public key, password, keyboard-interactive) and with which key.
Telepad reads it from the host's systemd journal with one SSH call when the page opens and
on **Refresh**, never in the background rounds: `journalctl` **without sudo**, the sshd lines
of the last 30 days (newest 5 000 at most) and the login user's `~/.ssh/authorized_keys` to
name the keys. Nothing on the host changes. On a host with a very large journal (a public
SSH server collects close to a million attack lines a month) the read can take a minute or
two; it runs in the background (up to 3 minutes) and the rest of Telepad keeps working.

Above the table: the login user, how it reads the journal (`systemd-journal`, `adm`, `wheel`
or root), since when the journal holds entries (on hosts that keep the journal only since
the last boot this can be short: few rows does not mean few logins), the number of logins,
and **Telepad logged in as … with …**: the key sshd actually accepted for this read (its
journal line carries this session's process id). That key is also marked **last used by
Telepad** on the [Authorized keys](#authorized-keys-list-add-revoke) page.

The table (made-up example):

| Time (host) | User | From | Method | Key type | Key name | Telepad | Fingerprint |
|---|---|---|---|---|---|---|---|
| 2026-11-24 08:37:42 | alice | 192.0.2.10 | publickey | ED25519 | id_ed25519 — alice@pc (this PC) | this read | SHA256:Qm3x… |
| 2026-11-23 17:00:27 | bob | 198.51.100.7 | publickey | ED25519 | [developer] bob@example.com | | SHA256:7hZp… |
| 2026-11-23 09:12:03 | carol | 198.51.100.8 | password | | | | |

- **Time** is the host's own clock and time zone. **Key name** is the comment (with its
  `[group]`) from the login user's `authorized_keys`, else a key of this computer, else
  *unknown key* (a key in another user's file, or one removed since).
- **Newest first** by default. Click a header to sort ascending, again for descending, a
  third time for newest first again; empty cells stay last.
- One **filter** box above each column title: text = contains (any case), `=x` equal, `!x` not
  equal, `>x` / `<x` (numbers by value, times as text, e.g. `>2026-11-20`), `NULL` empty,
  `!NULL` not empty. **Clear filters** empties them all.
- **Pager** (footer under the table, it stays visible while the rows scroll): *Record [21 - 40]
  of 279* on the left; on the right **Rows per page** (type a number and press Enter; 20 by
  default, empty = 100; more than 100 asks first because a long page is slow), first /
  previous, **Page [n] of N** (type a page number and press Enter), next / last, and the
  continuous-mode button ([Tables](#tables)).
- **Show this PC's logins** (off by default): logins from this PC's address with a key
  Telepad logs in with. Telepad does not reuse connections, so every refresh round is one
  login (about 1 440 a day per host at the default 60 s, see [Update Strategy](#update-strategy));
  hidden, they do not bury other people's logins. Your own `ssh` from this PC with the
  same key is hidden with them.

**Journal access.** A normal user cannot read the system journal. When the login user
cannot, the page says so and shows **Register Systemd Journal**: it opens an SSH terminal
on the host that prints

```
sudo usermod -aG systemd-journal <login user>
```

and runs it after you press Enter; sudo asks for your password there (Telepad never
handles it). It takes effect on the next login, so click **Refresh** when the terminal says
*Done*. **Unregister** (shown while the user is in `systemd-journal`) does the same with
`sudo gpasswd -d <login user> systemd-journal`. Users in `adm` (Debian / Ubuntu) or `wheel`
(Fedora / RHEL) and root can already read the journal and need neither.

The group only **reads** logs: no root, and logs cannot be changed or deleted. But logs
can hold sensitive text (sudo command lines of other users, service output, addresses), so
give it only to the account Telepad logs in with.

| Distribution | Works | Notes |
|---|---|---|
| Debian / Ubuntu | yes | journal kept across reboots; `adm` can read it too |
| Fedora / RHEL / CentOS / Rocky / Alma | yes | the journal is often kept only since the last boot (until `/var/log/journal` exists); `wheel` can read it too |
| Alpine, BusyBox, NAS without systemd | no | *Journal not available on this host* |

From the command line: `telepad-check --logins <alias>` prints the same read (newest 15).

### Security events

The **Security events** tab of a Log info page reads the host's logs on open and on Refresh
(1, 7 or 30 days): SSH (`auth.log` / `secure`, or the journal when there is neither), mail
(`maillog` / `mail.log` and other logs in `/var/log`, Postfix-based suites' `audit.log`),
web server access logs (nginx, Apache, Tomcat / Jetty; script pages only) and fail2ban. Root-only
logs need the security read helper. It shows the findings, then every event, or a summary
**By account** / **By address** (failed and successful logins, distinct addresses / accounts).

| Rule | Severity |
|---|---|
| One account failed from ≥ 5 addresses, or one address failed on ≥ 5 accounts | Warn |
| A login succeeded from an address with ≥ 5 failures, or from a new address of an account that had failures there | Fail |
| ≥ 5 successful logins of one account from one address within 10 seconds | Warn |
| A rejected mail address holds shell syntax (`$(`, backticks, `/dev/tcp/`, a pipe into a shell); addresses inside it are shown as **IOC candidate** (add them on the IOCs tab yourself) | Fail |
| A script page (`.php`, `.jsp`, `.asp`, `.cgi`…) answered 2xx but is not a known page: Fail for a POST or command-like parameters (`cmd=`, `c=`, `exec=`, `shell=`…), else Warn. **Approve all pages** makes the pages of this read the known ones | Fail / Warn |
| fail2ban jail counts | Info |

Thresholds are on Security → Settings. Findings also show on the Security page.

## Security (findings, read access, IOCs, Hunt)

Sidebar → Monitor → **Security**. Telepad reads the security state of every SSH host with the
same read-only collection as everything else: it never changes a host, never installs an
agent and uses `sudo` only as `sudo -n`. Findings also show on each host page (**Security**
section and the **Security** button) and, when they are a Fail, as a red **security** flag on
the Hosts table and cards.

### What is read, and when

| Tier | When | What |
|---|---|---|
| Live | every round | processes that hide what they are or run from temporary / hidden / deleted programs, established TCP connections, the mail queue (Postfix, Exim) |
| Slow | every 6 hours (Update Strategy) | startup entries, SSH keys of every account, hardening (mounts, passwordless sudo rules, programs root runs that anyone can change, firewall in memory vs saved), host audit results, detected applications |
| Daily | with the daily read, and the host's **Check integrity** / **Scan applications** buttons | package file checksums (`rpm -Va`, `debsums`, `dpkg --verify`), web roots, public folders, application rules, stale pid files, cron entries outside an application's managed block |
| On request | Log info page, Hunt | security events from logs, the IOC search |

### Severity

| Severity | Meaning |
|---|---|
| **Fail** | something is very likely wrong (a program running from `/tmp`, a new SSH key, a web shell, an IOC); flags the host |
| **Warn** | worth a look (a sensitive service on all interfaces, a risky sudo rule, firewall drift) |
| **Needs read access** | a check could not read what it needs as the login user — see *Read access* below; never shown as OK |
| **Info** | for your information (no approved state yet, fail2ban counts, a job that could not run) |
| **OK** | an audit result that passed (shown with **Show OK**) |

### Findings tab

One row per finding of every host (choose one host in **Host**): host, severity, check,
detail, first seen and status. Click a row for its details at the bottom: what was found, what
to do, the evidence lines, and the buttons:

- **Accept** (with a note) — a known and accepted finding stops flagging but stays visible
  under **Show accepted**, with who accepted it, when and why. **Remove accept mark** undoes it.
  Accept marks are kept in `telepad.db` and follow a renamed host.
- **Approve** — for findings about the *approved state* (startup entries, SSH keys, outbound
  destinations, web root scripts, web pages): adds the item to the host's approved state.
- **Approve all** — the first read of a host shows one Info row "Not approved yet: N items";
  Approve all makes everything the host shows now its approved state. From then on anything
  new or changed is a Fail until approved. Approvals are kept in `update.db` and written to
  the history.

### Checks

| Check | Severity | Fires when |
|---|---|---|
| Sensitive service on all interfaces | Warn | a port of the list (memcached, Redis, MySQL / MariaDB, PostgreSQL, MongoDB, Elasticsearch, etcd, Docker API, Kubelet, RabbitMQ management, admin consoles…; editable) listens on `0.0.0.0` / `::`, or a container publishes it on all interfaces |
| Mail queue | Warn / Fail | the queue has at least Warn (200) / Fail (1000) messages, or grew three rounds in a row; the top senders are the evidence |
| Host audit result / Audit result is stale | Fail, Warn / Warn | a result file says `fail` / `warn` (below), a Lynis report has warnings, or the result is older than 26 hours (the job stopped) |
| Security read helper | Warn / Fail | the helper is installed without its sudo rule, outdated, changed, or has other owner / mode / sudo lines |
| New startup entry | Fail | a new crontab line (any user), cron / systemd / init / xinetd / rc.local / profile.d / ld.so.preload / autostart file or line, or a new line in a login script, after Approve all |
| Startup entry runs from a temporary or hidden place | Fail | a startup line runs something from `/tmp`, `/var/tmp`, `/dev/shm` or a hidden folder, or pipes a download (`curl` / `wget`) or `base64 -d` into a shell |
| New SSH key / SSH key on an account without a login shell | Fail / Warn | a key in any account's `authorized_keys` that was not approved; a key on a `nologin` / `false` account |
| Process runs a deleted or in-memory program / from a temporary or hidden folder / hides what it is | Fail (Warn) | the program was deleted after it started or lives in memory only; it runs from `/tmp`, `/dev/shm` or a hidden folder (well-known tool folders like `~/.vscode-server` are fine); it calls itself a kernel thread or a system program but runs something else |
| Unknown process keeps the CPU busy | Warn | one process above 80 % CPU for 3 rounds (editable) |
| Shell or script interpreter holds an outbound connection | Fail | `sh`, `bash`, `perl`, `python`, `php`, `nc`, `socat`… connected to an internet address: the shape of a reverse shell |
| Outbound mail from a host that does not send mail | Fail | a connection to port 25 / 465 / 587 from a host without a mail server and not marked **Sends mail** |
| New outbound destination | Warn | a program connects to a port it was not approved for (destinations are approved by program and port, not by address) |
| Temporary folder allows running programs | Warn | `/tmp`, `/var/tmp` or `/dev/shm` without `noexec` |
| Risky passwordless sudo rule | Warn | a `NOPASSWD` rule allows `ALL`, a wildcard, or a program with a shell / file-read escape (editors, pagers, `find`, interpreters, package managers, mail tools…; editable). Only the rule line is read |
| Root runs a program anyone can change | Fail | a program in root's crontab or a system unit is writable by anyone, or sits in such a folder |
| Firewall rules in memory differ from the saved rules | Warn | `iptables-save` vs `/etc/sysconfig/iptables` / `/etc/iptables/rules.v4`, firewalld runtime vs permanent: what is lost on the next reboot. Docker / Kubernetes / fail2ban chains are left out |
| Changed package files | Fail | a program or library in `/bin`, `/sbin`, `/usr/bin`, `/usr/sbin`, `/lib*` differs from its package |
| Indicator of compromise seen | Fail | an IOC matches a connection, process, startup entry, container, file hash, or a Hunt hit |
| Password spraying or brute force / Login succeeded after failures / Burst of logins / Injection attempt in mail / Possible web shell request | Warn / Fail | from the Log info page's security events, see below |
| Web shell pattern / Script file changed in a web root / Secret or dump in a public folder | Fail / Warn / Fail | from the daily application scan, see *Application profiles* |
| Known-unsafe setting | Fail or Warn | an application rule matched, see *Application profiles* |
| Service reports running but its process is gone | Warn | a pid file names a process that no longer runs |
| Cron entry outside an application's managed block | Fail | a crontab with a `# …START` / `# …END` block has entries outside it |
| Application past end of support | Fail / Warn | PHP, Node.js versions past (or within 6 months of) their end of support |

### Read access (security read helper)

Many checks need root to read: other users' crontabs and keys, sudo rules, the programs of
other users' processes, firewall rules, root-only logs. When Telepad logs in as root, it
reads everything. Otherwise those checks show **Needs read access** with the places they could
not read.

**Set up security read access…** (host page, Security page, finding details) opens a terminal
on the host that:

1. offers to show the full text of a read-only helper, `/usr/local/libexec/telepad-secread`,
   and prints its SHA-256 next to the one Telepad expects;
2. prints the exact commands and the one sudoers rule, in `/etc/sudoers.d/telepad-secread`:

   ```
   Defaults!/usr/local/libexec/telepad-secread !syslog, !pam_session
   <you> ALL=(root) NOPASSWD: /usr/local/libexec/telepad-secread ""
   ```

   The `""` means the helper may be run with **no arguments** only; the `Defaults` line keeps
   it out of the auth log (it runs every round);
3. runs them after you press Enter; sudo asks for your password; the rule is checked with
   `visudo -cf` before it is installed.

Telepad never asks for broad rules such as `NOPASSWD: /bin/cat` or an editor: those hand out
root. The helper only reads; it never prints `/etc/shadow`, private keys or process
environments, and passwords in crontab or log lines are masked before they are shown or kept.
**Remove security read access…** deletes both files the same way. Telepad reports a helper
that was changed, has other owner / mode, or whose sudoers file holds other lines (Fail), and
one from an older Telepad (Warn: set it up again).

### Hosts tab

Every SSH host with its worst severity, counts, how it is read (root, helper, login user),
and when the integrity and application jobs last ran. Its menu: Show findings, Approve all,
Check integrity, Scan applications, Set up / Remove security read access.

### IOCs tab

The central list of indicators of compromise: **Address**, **Network** (CIDR), **Domain**,
**File path**, **File name** (`*` and `?` allowed), **SHA-256**, **Process name** and **Text**
(at least 4 characters, searched as is). Add one with a note and an optional expiry date, or
**Import…** a CSV (`kind,value,note,expires`), a plain text file (one value per line, the kind
is recognised for addresses, networks, hashes, paths and domains) or a STIX 2.1 bundle
(address, domain, file name and SHA-256 patterns; others are reported as skipped). **Export**
writes CSV, text or STIX (STIX cannot express paths, process names and text, those are left
out). Values with `|`, a backslash, a tab or a line break are refused. The list is part of the
Config page's export.

Every round the list is compared with the host's connections, processes, startup entries,
containers and file hashes; a match is a Fail.

### Hunt tab

Searches hosts for the IOC list: all SSH hosts, one group or cluster, or chosen hosts. Each
host searches its connections, processes, files (by path, name and SHA-256 in the usual
places, depth and time limited), crontabs, units and logs. Values travel as data lines and are
compared with `grep -F`, `find -name` or `test`; they are never run. Hits show in the results
table and as Fail findings on the host; each Hunt is written to the history. **Cancel** stops
hosts that have not started yet.

### Host audit results

Any audit script that already runs on a host (from cron) can report to Telepad by writing a
file in `/var/lib/telepad/audit/` named `<name>.result`:

```
status=fail
time=1797200000
name=Nightly audit
[FAIL] suspicious file in /tmp
[OK] firewall rules saved
```

`status` is `ok`, `warn` or `fail`; `time` (Unix seconds) is optional (the file's time is used
otherwise); the lines after the header are shown as evidence. A wrapper for an existing script:

```sh
#!/bin/sh
out=$(/usr/local/sbin/my-audit.sh 2>&1); rc=$?
case $rc in 0) st=ok ;; 1) st=warn ;; *) st=fail ;; esac
mkdir -p /var/lib/telepad/audit
{ echo "status=$st"; echo "time=$(date +%s)"; echo "name=My audit"; echo "$out" | tail -n 50; } \
  > /var/lib/telepad/audit/my-audit.result
```

The Lynis report `/var/log/lynis-report.dat` is read too (hardening index, warnings,
suggestions). A result older than 26 hours (editable) is **stale**: the job stopped.

### Application profiles

The slow read detects applications (Postfix and Postfix-based suites under `/opt`, Dovecot,
Exim, nginx, Apache, Caddy, HAProxy, Traefik, PHP / PHP-FPM, Node.js, Tomcat / Jetty /
WildFly, proxy and web containers, supervisord). The host page's Security section lists them
with a switch each (and **webroot**, **services**, **cron**) to turn a profile off for that
host. The daily **application scan**:

- looks in web roots (`/var/www`, `/srv/www`, nginx `root`s, Tomcat / Jetty `webapps`) for
  script files with command execution or dynamic class loading patterns, and lists every
  script file (its time) — after Approve all a new or changed script is a Warn;
- reports dumps, archives, `.env`, `.sql`, `.bak` and similar files inside web roots (names
  only, never contents);
- checks the **application rules**;
- reports pid files whose process is gone, and crontab entries outside an application's
  managed block.

**Application rules** are known-unsafe settings from public documentation, shipped with
Telepad (Security → Settings lists them). Add your own in `security_rules.toml` next to
`telepad.db`; a rule with the id of a shipped one replaces it:

```toml
[[rule]]
id = "app-monitor-capture"
profile = "mailsuite"            # a detected profile
title = "Monitor passes captured text to a shell"
severity = "fail"                # or "warn"
file = "/opt/*/conf/monitor.conf"              # the config file(s)
template = "/opt/*/conf/monitor.conf.in"       # optional: what the application rebuilds it from
running = "/opt/*/data/tmp/.monitor.*"         # optional: the copy the running service uses
unsafe = "(.*) changed"                        # text that makes it unsafe
safe = "([A-Za-z0-9_.-]+) changed"             # optional: text of the fixed form
regex = false                                  # true: unsafe / safe are extended regexes
max_version = "9.0"                            # optional version range
reference = "https://example.com/advisory"
```

The outcome: **unsafe setting active** (in the config file: the rule's severity), **fixed in
the file but not in the running copy** (Warn: restart the service), or **the template would
restore it on regeneration or upgrade** (Warn: fix the template too).

### Settings tab

Sensitive ports, mail queue thresholds, audit result age, busy CPU, the risky sudo programs
and the log rule thresholds; **Defaults** fills the form with the defaults, **Save** applies
them to every host at once. Stored in `telepad.db` (`security_settings`) and in the Config
export.

## Certificates

Sidebar → Monitor → **Certificates**: every TLS certificate your hosts serve and keep, with who
issued it, when it expires and what is wrong with it. Read-only, with each host's slow read
(every 6 hours; **Read now** on the host page), as the login user or as root through the
[security read helper](#read-access-security-read-helper). `openssl` must be installed on the host.

**What is read.**

- **Ports.** Telepad connects to `127.0.0.1` on the host (never from your computer) on the TLS
  ports that listen there: 443, 8443, 9443, 465, 993, 995, 636, 7071, and with STARTTLS 25 / 587
  (SMTP), 143 (IMAP), 110 (POP3); on ports containers publish for their 443 / 8443 / 9443; and on
  the extra ports of the host (below).
- **Names (SNI).** A proxy or mail server picks the certificate by the requested name, so each
  port is asked once without a name (its default certificate) and once per name: `hostname -f`,
  `server_name` of the host's nginx configs and of Nginx Proxy Manager's proxy hosts, mail-suite
  per-domain certificates (`/opt/*/conf/domaincerts`), and the extra names of the host. A
  container's port is asked with its default and the extra names only (the proxy names belong to
  the host's own ports and to Nginx Proxy Manager's container). At most 150 names per read.
- **Files.** Certificates (never keys) in `/etc/letsencrypt/live/*/cert.pem`, acme.sh folders
  (`~/.acme.sh`, `/root/.acme.sh`, `/root/le_deploy`), mail-suite certificates
  (`/opt/*/ssl/*/commercial/commercial.crt`, `/opt/*/conf/domaincerts/*.crt`), Nginx Proxy
  Manager's Let's Encrypt (`live/npm-*`) and uploaded (`custom_ssl/npm-*`) certificates, and the
  extra paths of the host. Files root alone may read are listed as "not readable" without the
  helper.

**The table** (one row per port + name, and per file; worst first; **Show all** also lists the
ones that are fine): host, status, where (`:443 tls`, `:993 imap`, `:8443 (container web)`,
`file /etc/…`), name, subject / SANs, kind, issuer, expiry date, days left (amber / red), checks.

| Kind | How it is recognised |
|---|---|
| **Let's Encrypt** | issuer organisation Let's Encrypt (R10, R11, E5, E6 …) |
| a vendor (**GoDaddy**, Sectigo, DigiCert, GlobalSign …) | the issuer's name; any other certificate the host trusts shows its issuer |
| **Self-signed** | subject = issuer |
| **Private CA** | an issuer the host does not trust |

| Check | Status |
|---|---|
| Expires within 21 days (Let's Encrypt, which renews at about 30: renewal failed) / 30 days (others) | Warn |
| Expires within 7 days, or expired | Fail |
| The name asked for is not in the certificate | Warn |
| The chain does not verify (an intermediate certificate is missing) | Warn |
| **Ports disagree**: the same name (or the same default certificate) served with different certificates on different ports — e.g. 443 renewed, 25 / 993 still old | Warn |
| **Renewed but not deployed**: a certificate file for the name expires later than the one served (reload or redeploy) | Warn |
| A file no checked port serves / an Nginx Proxy Manager certificate no proxy host uses | information |

Self-signed and private-CA certificates stay quiet until they expire. Right-click a row:
**Mark expected** (it never flags), **Watch** (a self-signed / private-CA certificate flags like
any other), **Open host**. Marks are kept with the host and shown next to the status (`OK · expected`, `Warn · watched`). A file that a port serves is flagged on
the port's row only. The thresholds are above the table (Save applies them at once).

**Flag.** The Hosts table and cards show **cert 5d** (red at Fail, amber at Warn; hover for the
row and the reason).

**Host page → Certificates.** The host's rows, when they were read, what could not be read,
**Read now**, and **Extra ports, names and certificate files**: ports (`8443 10443`), SNI names
(`portal.example.com`), files (one absolute path or glob per line); **Save and read** checks them
and reads the host again.

`telepad-check --certs [--json] [alias ...]` prints the same rows (exit 3 when a row is a Warn or
Fail that is not marked expected).

## Docker actions

Each container row has a **☰** menu, and each docker compose stack a **Compose** menu.
Telepad never changes a container by itself: every action opens a terminal on the host
that prints the exact command and runs it only after you press **Enter**. **Kill**,
**Remove** and compose **Down** ask you to type `yes`. If your user may not use Docker
directly, the command runs with `sudo` and sudo asks for your password there.

| Menu | Actions |
|---|---|
| Container ☰ | Shell (`docker exec -it`, bash if present), Logs (`logs -f --tail 200`), Start, Stop, Restart, Pause, Resume, Kill, Remove (`rm` without `-f`: stop it first; volumes are kept) — only the ones that fit the container's state |
| Compose | Logs, Up (`up -d`), Restart, Stop, Down (`down` without `-v`: named volumes are kept), run with the stack's own folder, project name and files |
| Portainer stack | **Open stack** (#176): the stack's page in Telepad (Containers / Editor), through the registered Portainer whose environment is this host; if its Portainers are not read yet they are read first, several matches ask which one, none says so (register the Portainer on the Portainers page). Then **Open in Portainer** when the Portainer server runs on this host, otherwise "change it in Portainer". The Compose menu's terminal actions stay off for Portainer stacks |

**How it runs…** (container ☰) reads `docker inspect` and the stack's compose files
(read-only) and shows a `docker run` command rebuilt from them, with **Copy** buttons.
Image defaults (environment, command) appear as options, and values whose name looks
like a secret (`PASSWORD`, `TOKEN`, `KEY`, …) or passwords inside URLs are shown as `***`.
Portainer keeps its stacks' compose files inside its own volume, so they are not shown.

Example (made-up container):

```
docker run \
  -d \
  --name shop-db \
  --restart unless-stopped \
  --network shop_default \
  -p 127.0.0.1:3307:3306 \
  -v shop_db:/var/lib/mysql \
  -e 'MARIADB_ROOT_PASSWORD=***' \
  mariadb:11
```

## Swarm and Kubernetes

When a host is a **Docker Swarm** manager, or can read a **Kubernetes** cluster with
`kubectl`, `k3s kubectl` or `microk8s kubectl` (its own kubeconfig, or `sudo -n` when
allowed), the host page gets a **Cluster** section and the overview's Docker cell a badge
(*Swarm manager*, *Swarm worker*, *k8s*).

- **Swarm**: nodes (status, availability, leader), services with replicas running /
  wanted, stacks, and tasks that should run but do not. Workers only show their role: the
  cluster can only be read on a manager.
- **Kubernetes**: nodes (ready), deployments, statefulsets and daemonsets with ready /
  wanted pods, and problem pods (not running, waiting such as `CrashLoopBackOff`, or
  restarted 5 times or more).
- A degraded cluster (node down, missing replicas, problem pods) raises a red
  **cluster** flag in the Flags column.
- Several managers of one cluster, or one machine under two aliases, show the cluster
  once; the others say "Same cluster as …" with a link.

Actions work like the [Docker actions](#docker-actions): a terminal shows the exact
command and runs it after you confirm.

| Where | Actions |
|---|---|
| Swarm service ☰ | Logs (`docker service logs -f`), Restart (rolling, `service update --force`), Scale… (the terminal asks for the number of replicas) |
| Swarm node ☰ | Drain, Pause, Activate (`docker node update --availability`) |
| Swarm stack ☰ | Remove stack (`docker stack rm`, type `yes`) |
| Kubernetes workload ☰ | Logs, Rollout restart, Scale… (not for daemonsets) |

Collection stays read-only, every cluster command has a time limit, and long lists are
capped (500 services, 1000 workloads per kind, 100 problem pods).

## Refreshing

All monitored hosts are checked at start, then by themselves as set on the
[Update Strategy](#update-strategy) page. **Refresh all** checks every host now;
**Refresh** on a host checks only that one. Pausing — all hosts or single hosts — is on the
same page: **Pause all** stops every automatic check until **Resume**, and a paused host is
not checked by itself (no SSH, no ping) and skipped by **Refresh all**, while its own
**Refresh** still reads it. The status bar says *Paused …* or *N hosts paused*; click it to
open the page.

Not everything is read on every round. By default automatic checks read:

| What | How often (default) |
|---|---|
| Ping (host up or down, no SSH) | every 30 s |
| Uptime, load, CPU, memory, disks, sensors, Docker, Swarm, Kubernetes | every minute |
| IP addresses, listening ports, pending updates, reboot needed | every 6 hours |
| Hostname, OS release, kernel, architecture, CPU model | once a day |

**Refresh** and **Refresh all**, a new or edited host and a host that has just rebooted
(uptime went down) read everything. When SSH fails, Telepad checks whether the machine is
up: ping first, and for hosts whose firewall drops ping a TCP connect to their SSH port
(opened and closed again, nothing sent). A host that answers either is tried over SSH again
on the next round. A host that answers neither is only checked on the following rounds (no
ssh connection, no timeout to wait for); as soon as it answers ping or its SSH port opens
everything is read again, and ssh is still tried after the SSH retry time (10 minutes by
default). Hosts reached through ProxyJump / ProxyCommand cannot be checked from this
computer: they are tried over SSH again on the next round after one failure, and wait for
the SSH retry time after two failures in a row. Remote Desktop hosts are always just ping +
port check.

Pending updates are what the host's own package lists say: Telepad never runs
`apt-get update`, `dnf makecache` or anything else that changes a host. A host refreshes its
lists itself (e.g. `unattended-upgrades`, `dnf-automatic`, or you).

### Last known info after a restart

OS and CPU info, addresses, listening ports and pending updates are kept in `update.db`
each time they are read. When Telepad starts, every host shows them at once — the
Hosts table says *last known: Ubuntu 24.04 LTS* until the host answers, and the host page
shows **Last known: …** and how old the info is (*OS and CPU info read 3h 10m ago*). They
are not read again before they are due, so a restart does not re-read every host's OS and
updates. A deleted or renamed host's saved info is dropped.

## Update Strategy

**☰ ▸ Update Strategy…** opens a page (an inner window that comes back with its workspace)
for everything about refreshing: pause all or single hosts, and what Telepad checks by itself:

```
Automatic checks are running.   [⏸ Pause all]
On  Check                            Reads                                         Every       Allowed
☑   Ping                             Host up or down, without SSH (RDP: probe)     30  [s  ▾]  10 s – 1 h
☑   Live metrics                     CPU, memory, disks, sensors, Docker, …        1   [min▾]  15 s – 1 d
☑   Network & updates                IP addresses, listening ports, updates, …     6   [h  ▾]  1 min – 7 d
☑   System info                      Hostname, OS release, kernel, CPU model       1   [d  ▾]  1 min – 7 d
    Retry SSH for unreachable hosts  Down hosts (no ping, SSH port closed) are only …   10  [min▾]  1 min – 1 d
[✓ Save]  [Revert]  [Reset to defaults]

Hosts
[search host, IP, OS]  [⏸ Pause 54 listed]  [▶ Resume 2 listed]   2 paused
    Host      Updated           Ping
●   web01     12s ago           3 ms      [⏸ Pause]  [⟳ Refresh]
●   backup01  ⏸ paused · 2h ago  —        [▶ Resume] [⟳ Refresh]
```

| Control | Does |
|---|---|
| **Pause all** / **Resume** | Stops / restarts every automatic check (SSH and ping) for all hosts. Saved, so Telepad starts paused after a restart if you left it paused. |
| **On** | Turn a check off: it never runs by itself (Refresh still reads it). The interval stays for when you turn it on again. Live metrics off still reads *Network & updates* and *System info* when they are due. |
| **Every** | Number and unit (s, min, h, d). Values outside **Allowed** are refused on Save with the reason. |
| **Save** | Checks and saves the form to `update.db`; applies from the next round, no restart. |
| **Revert** | Back to what is saved. |
| **Reset to defaults** | Puts the defaults in the form (ping 30 s, live 1 min, network & updates 6 h, system info 1 d, SSH retry 10 min); **Save** keeps them. |
| **Hosts** list | Every monitored host with its state, when it was last read and its last ping. **Pause** / **Resume** on a row pauses that host (saved in `update.db`, kept when the host is renamed, dropped when it is deleted); **Pause _N_ listed** / **Resume _N_ listed** do it for the hosts the search box lists; **Refresh** reads that host now. |

A host can also be paused from its host page (**Pause updates** / **Resume updates** next to
**Refresh**) and from its right-click menu. The Hosts table shows ⏸ in the *Updated* column
of a paused host; its last values stay on screen.

**Ping check.** Every monitored host is pinged on its own timer, without SSH, so the up /
down count moves between live rounds. A host that answered ping before and misses two pings
in a row is shown down at once (*no ping reply — the host looks down (ping check)*) instead
of waiting for an SSH timeout; when it answers again it is read straight away. Hosts whose
firewall drops ping are never marked down by the ping check. For a host that is down, the
ping check also tries its SSH port when ping gets no reply, so a host that drops ping comes
back as soon as SSH is listening; hosts that are up are only pinged (no extra connections in
their sshd log). The host page shows the last check (*ping 12 ms · 5s ago*, *no ping reply,
SSH port open · 5s ago*). Hosts behind ProxyJump / ProxyCommand are not ping checked.
Remote Desktop hosts get their usual ping + port probe on the ping timer.

If `update.db` cannot be opened the status bar says so; the defaults apply and changes last
until Telepad closes.

Up to 12 hosts are checked at the same time,
each with an 8 s connect timeout and a 40 s total timeout, so one slow host never holds
up the others. The window stays responsive while hosts load.

## Adding, editing and removing hosts

**Add host…** at the top of the [Host Management](#host-management-compare-with-an-openssh-config)
page (Telepad database side; sidebar → **Host Management**)
opens the editor and saves the host straight into Telepad:

| Field | Meaning |
|---|---|
| **Alias (Host)** | Name used in ssh and in Telepad: letters, digits, `.`, `_`, `-` |
| **Description** | Free text shown under the name |
| **Group**, **Cluster** | Optional; pick one made on the [Groups / Clusters](#groups-and-clusters) pages |
| **HostName / IP** | Address to connect to (empty = the alias itself) |
| **User**, **Port**, **IdentityFile** | As in an OpenSSH config; empty = ssh's defaults. For IdentityFile, the arrow next to the field lists the private keys found in `~/.ssh`; **Browse…** opens in `~/.ssh` (on macOS press Cmd+Shift+. in the dialog to see other hidden folders); typing `~/.ssh/id_ed25519` works too |
| **Access** | **SSH (monitored)** or **RDP only (Windows)** |
| **Monitored** | Untick to keep a host in the list (for SSH/RDP buttons) without polling it |
| **Other ssh options** | One `Keyword value` per line, e.g. `ProxyJump bastion`, `KexAlgorithms +diffie-hellman-group1-sha1` or `LocalForward 8080 127.0.0.1:80`; values are written to the ssh config exactly as typed (quote an argument yourself if it contains spaces) |

**Edit** changes a host, **Clone** starts a new host with the same User, Port and
IdentityFile, and **Delete** removes it after a confirmation. Right-click a host in the
list for the same actions. Every change regenerates `telepad.ssh_config` immediately.

**Windows servers without SSH:** with Access set to **RDP only**, Telepad never opens an
SSH connection to the host. It pings it and tests the RDP port (3389, or the Port you
set); the host is up if either answers. **RDP** opens Remote Desktop (`mstsc` on Windows).

### Remote Desktop settings

![Remote Desktop settings in the host editor](images/rdp-settings.png)

In the editor's **Remote Desktop settings** section:

- **Save Remote Desktop settings for this host** (untick to forget them).
- **Import .rdp…** / **Export .rdp…**
- **Display**: full screen, a window of a set size, or fit the window.
- **Bring along**: clipboard, printers, drives.
- **RD Gateway**, used always or when needed.
- **Server check**, and the **Password**: not saved unless you click **Save in Credential
  Manager** (Windows), never in `telepad.db`.

The editor's **Remote Desktop settings** section (open for RDP-only hosts, folded for SSH
hosts) keeps how Remote Desktop should connect, so **Open RDP** starts with them every
time. Tick **Save Remote Desktop settings for this host**; untick it to forget them.

| Field | Meaning |
|---|---|
| **Address**, **Port** | empty: HostName and 3389 (an RDP-only host's own Port) |
| **User / domain** | the login Remote Desktop fills in (`DOMAIN\user`) |
| **Display** | Full screen, a Window of a set size, or **Fit the window** (the remote desktop takes the window's size); **All monitors**; **Scale to the window** (`smart sizing`: the remote desktop keeps its size, e.g. 1920 × 1080, and is shrunk or stretched to fit); colour depth |
| **Bring along** | Clipboard, Printers, Drives (`*` = all, or letters such as `C:;D:`) |
| **Sound** | played here, on the remote computer, or off |
| **Session** | Admin session (`/admin`), network detection |
| **RD Gateway** | a gateway host, used always or only when needed |
| **Server check** | what Remote Desktop does when it cannot verify the server: warn, refuse, or connect |

**Import .rdp…** reads a file saved by Remote Desktop Connection (UTF-16 as `mstsc`
writes it, or UTF-8) into the section; lines Telepad has no field for are kept as they
are and listed under the section (**Drop them** removes them). A saved password in the
file is ignored. **Export .rdp…** saves the section as a `.rdp` file for another
computer. Settings travel with Telepad's JSON export / import, follow a renamed host and
go when it is deleted. They are never written to an OpenSSH config.

```mermaid
flowchart LR
    s[("telepad.db<br/>rdp_settings")] --> open["Open RDP"]
    open -->|Windows| m["temporary .rdp<br/>→ mstsc"]
    open -->|macOS| w["temporary .rdp<br/>→ Windows App"]
    open -->|Linux| x["xfreerdp arguments<br/>(Remmina: the file)"]
```

On Windows and macOS **Open RDP** writes a temporary `.rdp` file readable only by you,
starts the client with it and removes it half a minute later. On Linux the settings
become `xfreerdp` arguments; what `xfreerdp` cannot do (single drive letters, the server
check, extra lines) is named in the status bar. SSH hosts with saved settings get **Open
RDP** in their right-click menu too.

**Passwords**: Telepad stores none — not in `telepad.db`, not in the `.rdp` file. On
Windows the section has **Password** fields and **Save in Credential Manager**: Windows
keeps it as `TERMSRV/<address>` for the user (`DOMAIN\user`), exactly where Remote
Desktop's own *Remember me* puts it, so **Open RDP** logs in without asking. The section
shows whether one is saved (*checking…* while Windows answers, *saving…* after a click, the buttons
wait meanwhile); **Forget** removes it. Telepad never reads it back. On macOS
and Linux the client asks and keeps it in its own keychain.

When an SSH check fails, the error says whether the host still answers ping or has its SSH
port open, so a machine that is down looks different from one where only SSH is broken.

## Import and export

Import and export are at the top of the **Host Management** page, on the Telepad database
side (sidebar → **Host Management**): the **Import** menu and **Export…**.

- **Import → From ~/.ssh/config** imports your own OpenSSH client config in one click.
  To compare it host by host and copy changes in either direction, use
  [Host Management](#host-management-compare-with-an-openssh-config).
- **Import → From a file…** reads any file you pick:
  - an **OpenSSH client config** (any file that is not JSON);
  - **JSON** with a list of hosts: a Telepad export from any version, `{"hosts": [...]}`
    or a bare `[...]`. Common field names are understood, in any case and with or
    without `_`/`-`: `alias`/`name`/`host`, `hostname`/`ip`/`address`, `user`/`username`,
    `port`, `identity_file`/`key`, `description`/`note`/`comment`, `access` (`ssh`/`rdp`),
    `monitored`/`unmonitored`, and `options` as `[["Keyword","value"]]` or `{"Keyword":"value"}`.
    A host needs at least a name or an address.

  Either way a preview comes first:
  - **Merge — add new, update same alias, keep others**: new hosts are added at the
    end of the list in imported order; updated hosts keep their place.
  - **Replace — hosts become exactly this list**, in the order of the import. The preview
    counts and names the hosts it deletes, also rows of `telepad.db` that Telepad does not
    list because their name is not usable.

  An import is all or nothing: if any host is invalid, nothing changes. Global
  `Host *` / `Match` blocks are imported too.
- **Import → From pasted text…** opens a text box: paste with Ctrl+V or
  **Paste from clipboard**, then **Next: preview**. It reads OpenSSH config text
  (`Host` blocks) or JSON as above, or a simple list with one host per line:

  ```
  web01 admin@192.0.2.10
  nas01 192.0.2.20:2222
  198.51.100.7
  ```

  that is `[alias] [user@]host[:port]` (without an alias the address becomes the
  alias; port 22 when none is given). Blank lines and `#` comments are skipped.
  Lines that cannot be read and invalid hosts are left out and listed with their
  line number in the preview; the other hosts can still be imported. If nothing
  can be read, the window stays open and says why.
- **Export…** writes `.json` (re-importable, keeps every field, with the groups and
  clusters and their descriptions) or OpenSSH config text. Hosts that are not monitored or
  RDP-only are marked with `# telepad: not monitored` / `# telepad: rdp only` comments,
  and a host's group / cluster with `# telepad: group <name>` / `# telepad: cluster <name>`,
  so they round-trip (JSON fields `group` / `cluster`; a name that does not exist yet is
  created on import).

`telepad.db` is a normal SQLite file: back it up by copying it while Telepad is closed,
or use Export (hosts) or [Config → Export all…](#config-all-settings-export--import) (every
setting). You can also inspect it with any SQLite tool.

## Config (all settings, export / import)

**Config** (sidebar, below **Host Management**) shows every file Telepad keeps its
configuration in and lets you change it in one place. Telepad stores its configuration in
SQLite databases; **JSON** is only the form you edit and export (Telepad does not use TOML).
Passwords and tokens stay in the OS password store and private keys in their files: they are
never shown, exported or imported here.

![The Config page: every configuration file with its size, time, schema and kind](images/config.png)

The page has three tabs:

- **Files**: `telepad.db` (hosts, groups, clusters, Remote Desktop settings, Portainers,
  database connections, settings), `preference.db` (workspaces), `update.db` (Update
  Strategy, paused hosts, last known info), `history.db` (transfer / SQL / Portainer log),
  the generated `telepad.ssh_config`, `.env` (the fallback key path) and, when there is one,
  the OpenSSH `config` the first start imported. Each row shows the size, when it changed
  (UTC), the schema version of a database, whether Telepad changes it here (**editable**),
  only reads it (**read-only**) or does not find it (**not there**), the full path and
  **Open folder**.
- **Settings**: a form with **Appearance** (theme, sidebar icons only, Hosts as cards,
  editor colours and keys), **Software update** (check, repository, install automatically),
  **SSH** (fallback key = `SSH_IDENTITY_FILE` in `.env`, used after Telepad restarts; the
  Host Management file) and **Database connections** (user, database, Read-only of each saved
  connection; passwords stay in the OS store). **On their own pages** lists hosts, groups,
  clusters, Portainers and the Update Strategy with **Open** buttons; workspaces are in the
  workspace menu of the top bar. The tab shows **●** while it has changes; **Revert** drops
  them.
- **JSON**: the whole configuration as one document (`"format": "telepad/config"`) in
  Telepad's editor, with find, go to line and JSON colours. **Save…** checks the whole
  document first: a JSON mistake is listed with its line, and invalid values (a host twice, a
  Portainer on a host that does not exist, an interval outside the Update Strategy limits, an
  unknown current workspace, …) are listed by name. Nothing is written while there is a
  problem. A JSON save works as **Replace**: what you delete in the document is removed
  (for example a saved database connection).

**Save…** (form or JSON) and **Import…** never write at once. A preview lists, per area
(Hosts, Global OpenSSH options, Groups, Clusters, Remote Desktop settings, Portainers,
Settings, Database connections, Workspaces, Update Strategy, Paused hosts, Fallback key), how
many items are added, changed and removed. **Apply** (red when something is removed) first
copies `telepad.db`, `preference.db` and `update.db` (and `history.db` when history comes
in) to `<file>.telepad-<date>-<time>.bak` next to them, readable by you only, then writes.
The result lists the backups with **Open folder**. If writing fails, the preview comes back
with the error.

**Export all…** writes `telepad-config-<date>.zip` with `manifest.json` (Telepad version,
schema versions, time) and `config.json` (the JSON tab's document); tick **with history** to
add `history.json`. **Import…** reads such a zip (other zips, and zips from a newer Telepad
whose format this one cannot read, are refused) and shows the preview with **Merge** (add
new items, update existing ones, keep the rest; the workspace you are in stays) or
**Replace** (make the configuration exactly the file). History entries are added once each.
When the imported layout of your workspace differs from the screen, its windows open as
when you switch workspaces (with the same question if something unsaved would go). After an
import the page lists what to do by hand on this computer: database passwords and Portainer
tokens to enter again, and key files (IdentityFile, fallback key) that are not here.

`telepad-check --export-config <file.zip> [--with-history]` writes the same zip without the
GUI, for scheduled backups.

## Host Management (compare with an OpenSSH config)

**Host Management** in the sidebar shows Telepad's hosts (database
icon, left) next to the hosts of an OpenSSH config file (monitor icon, right), so the two
can be kept in step in either direction. Nothing is written to either side until you click
**Apply** — except the buttons under **Telepad database**: **Add host…**, **Import**
(from a file, from `~/.ssh/config`, from pasted text) and **Export…** work at once, as
described in [Adding hosts](#adding-editing-and-removing-hosts) and
[Import and export](#import-and-export). (**Add to Telepad…** in the toolbar below is
different: it waits for Apply like every change in the list.)

![Host Management: Telepad's hosts next to an OpenSSH config, with the differences per host](images/host-management.png)

**Which file:** `~/.ssh/config` at first. **File…** picks another file, **Folder…** a folder
(its `config` file is used); the choice is remembered. **Reload** reads the file again. A
file that does not exist yet counts as empty and is created on Apply.

**The list:** one row per alias, with

- **=** the same on both sides,
- **≠** different — the column on the right names the fields (HostName, User, Port,
  IdentityFile, Options, Description, Not monitored, RDP only, Group, Cluster),
- the database icon: only in Telepad; the monitor icon: only in the config.

**Filter** narrows the rows by alias, address or description; **Only differences** hides the
rows that are the same. Aliases defined together with others on one line (`Host jump
bastion`) or by a pattern are listed as **shared Host line**: they can be copied to Telepad,
but not changed in the file (do that by hand).

**Per host:** **→** copies Telepad's host to the config, **←** the config's host to Telepad;
the pencil edits the host on that side, the bin deletes it there; **↶** undoes the pending
changes of that host. Tick several rows to do the same for all of them (copy, delete, undo).

**All at once:**

- **Telepad → config** / **Config → Telepad**, each as **Merge** (add missing hosts, update
  different ones, keep hosts only the target has) or **Replace** (the target becomes a copy:
  hosts only the target has are removed; shared lines, `Host *` and `Match` stay).
- **Sync**: hosts only on one side are copied to the other; hosts that differ are marked
  red and you pick a side for each with → or ← before you can apply.

**Add to Telepad… / Add to config…** opens a small form (alias, HostName, User, Port,
IdentityFile, description, group, cluster, other options one per line, Not monitored, RDP only). Edits use
the same form. Hosts are checked like in the host editor.

Changed hosts are marked **pending** and counted at the bottom. **Discard** drops them.
**Preview and apply…** shows Telepad's changes and the config file as a diff (`-` removed,
`+` added); **Apply** writes them:

- Before the config is written, a copy is saved next to it as
  `config.telepad-YYYYMMDD-HHMMSS.bak` (UTC time). The file is replaced in one step and
  keeps its permissions.
- Only the blocks of the hosts you changed are rewritten. Comments, `Include`, `Match`,
  `Host *`, shared lines and the order of everything else stay as they are; new hosts go
  after the last host block, before `Host *` / `Match`. Telepad's description and its
  "not monitored" / "rdp only" marks and the group / cluster are written as `#` comments, as by Export.
- If the file was changed by something else since it was loaded, Apply stops: click
  **Reload** (your pending changes stay) and look at the preview again.
- Telepad's changes are saved in one transaction; a renamed host keeps its place in the list.

**Typical jobs**

- *First start, hosts already in `~/.ssh/config`*: **Config → Telepad ▸ Merge**, look at the
  preview, **Apply**. Telepad now has every host; the file is not touched.
- *A colleague added hosts to Telepad and you want `ssh <alias>` to work in a terminal*: tick
  **Only differences**, select the hosts that are only in Telepad, **→**, **Preview and
  apply…**. The backup next to the file lets you go back.
- *Both sides changed*: **Sync** copies the one-sided hosts and stops on every host that
  differs until you pick a side; the **Differences** column names the fields (in the picture,
  web-02 has another Port in the file).
- *A host is gone*: the bin on the side where it should go, then Apply.

## Files (upload / download / manage / edit)

![A file window: this computer on the left, the host on the right, the transfer panel below](images/files.png)

**Open files…** in a host's window opens a file window (**This computer files** in the sidebar opens one for this computer on both sides), WinSCP style: **This computer**
on the left, the host on the right. It logs in as the host's normal SSH login (the same
user and key as **Open SSH**); nothing has to be installed on the host. Several file
windows can be open at once, one per host.

In a small window the panel below the lists (Transfers, History, Shelf, Search, Disk use) gets
smaller first — at most about half the window's height; drag the line above it to change it —
and the lists always keep room for a few entries. If the window is still too small, the file
window scrolls up and down instead of laying its parts over each other.

- **Top bar**: the host and `user@address`, then how files are copied:
  - **SFTP** — the normal case (the host's `sftp-server`, which every OpenSSH server has
    unless it was switched off).
  - **⚠ no SFTP on the host: copies with scp** — the host has no SFTP server. Telepad then
    lists folders with a small read-only `sh` script and copies with `scp -O`. There is no
    overwrite question and no progress bar in this mode: scp replaces files of the same name.
  - **Hidden files** shows names starting with `.`.
  - **Use rsync** — only shown when rsync is installed both on this computer and on the
    host (otherwise the reason, for example *rsync is not installed on this computer*).
- **Panes**: each has a filter box in its title row that narrows the list by name, and a row to
  move between folders:
  - **Back** and **Forward** through the folders shown in this pane (also Alt+Left / Alt+Right
    and the side buttons of the mouse), **Up**, **Home** and **Refresh**. After Up or Back the
    folder you came from is selected.
  - The **path**: click a part to open that folder; **…** holds the parts that do not fit. Click
    beside the parts, or press Ctrl+L, to type a path and press Enter (Esc goes back; on this
    computer `~` is your home folder).
  - The **clock** lists the last 15 folders visited on that computer.
  - The **star** holds your **favorites**. **Add this folder** adds the folder shown; **Add to
    favorites** on the right-click menu adds a folder of the list. **Edit favorites…** renames,
    reorders and removes them; nothing changes before **Save**. When a favorite cannot be
    opened, the error is shown with **Remove from favorites** next to it.
  - Visited folders and favorites are kept per computer: those of a host follow it when it is
    renamed and go when it is deleted, those of this computer are the same in every file window.
    They are part of **Export all…** on the [Config page](#config-all-settings-export--import).

  The columns are Name, Size, Modified (UTC) and Permissions, plus Owner on the
  host side; click a header (anywhere in it) to sort, click it again to reverse. Folders are listed first.
  - Click anywhere on a row (icon, name, size, date, permissions) to select it; Ctrl+click
    adds or removes rows, Shift+click selects every row from the one clicked last. The **..** row can be highlighted too, but it is
    never copied, deleted or changed.
  - Double-click a folder (or **..**) to open it; drag any part of a row to copy it. A link
    or junction opens at the folder it points to (the path bar shows that folder): Windows' old
    `My Documents`, `Application Data` … junctions open `Documents`, `AppData\Roaming` ….
  - On this computer, files and folders Windows marks hidden or system are shown only with
    **Hidden files**, as in Explorer.
  - Both folders are remembered per host for the next time the window opens.
  - The **status row** under each list shows the number of items (*12 of 40 items* when hidden
    files or a filter leave some out), how many are selected and their size (folders are not
    counted), and on the right the free space of the drive or file system. A host shows it when
    its SFTP server can tell (OpenSSH can); without SFTP, and on network shares without a drive
    letter, it stays empty.
  - The list can be used [from the keyboard](#keys-in-a-file-window).
- **Copy** the selected files and folders (folders with everything in them):
  - **Upload** (local → host folder) or **Download** (host → local folder), or
  - **F5** copies the selection of the active pane to the other pane, or
  - drag the files onto the other pane.
- **Files exist already**: before a copy starts, Telepad lists every file that is there
  already, with both sizes and times. Choose for each one in the **Do** column, or **For all of
  them** above the table: **Overwrite**, **Skip** (chosen at first), **Newer only** (overwrite only
  when the copied file is newer) or **Keep both** (the copy gets a free name beside the existing
  file: `name (2).ext`). **Start** begins the copy; **Cancel transfer** copies nothing.
- **Transfers** (bottom): every copy, newest first, with a progress bar (bytes done, speed,
  time left, current file) and **Cancel**. A finished row says how many files were copied, skipped
  or failed; failures are listed under **error(s)**. **Clear finished** removes the
  finished rows. When several copies run or wait, a line above them shows the total and the time
  left.
  - **Pause** / **Resume** holds one copy, **Pause all** / **Resume all** every one of the window; a
    paused file goes on where it stopped. scp and rsync cannot be paused.
  - **Retry** on a copy that failed, was cancelled or has failed files copies only what is
    missing. Your answers about existing files hold. After a lost connection, a file that
    stopped half way goes on from its `.telepad-part` when its source still has the same size and
    time, else it starts again (text files and copies between two hosts always start again).
    After a Synchronize, synchronize again instead. Without SFTP on the host Retry is off.
  - **Queue**: copies of 64 MiB or more in one window run one after the other (*waiting for the
    large copy before it*); **Sooner** / **Later** change the order. Smaller copies start at once.
  - **Notification**: when a copy that took 10 seconds or more ends while another program is in
    front, the system shows a notification (on Windows it appears under *Windows PowerShell*).

Files are written next to their target as `<name>.telepad-part` and renamed only when
complete, so a cancelled or failed copy never leaves half a file in place of a good one. The part
of a failed file stays for **Retry**; a cancelled one is deleted.
Copied files keep their modified time (so **Newer only** works the next time). On the host,
new files get the permissions the host's umask gives them; Telepad never runs `sudo`, so
only folders the login user may write to can be changed.

**rsync**: with **Use rsync** ticked, Upload / Download first run `rsync --dry-run` and list
what would change (*rsync would change N path(s)*); **Run rsync** then copies them. **Cancel**
stops rsync at any time; what it copied whole stays, and **Retry** goes on from there. rsync
copies only what differs and never deletes anything on the other side.

### Managing files

Each pane has a toolbar under its path, and the same actions on the right-click menu of a
row (right-clicking a row that is not selected selects it first), which also has **Select
all** and **Invert selection**.

| Action | Toolbar / menu | Key | What it does |
|---|---|---|---|
| Edit | **Edit** | F4 | One selected file opens in the editor (see [Editor](#editor)); double-clicking a file does the same. |
| New folder | **Folder** | F7, Ctrl+Shift+N | Asks for a name and creates the folder in the pane's folder; it is selected afterwards. |
| New file | **File** | | Creates an empty file. |
| Rename | **Rename** | F2 | One selected item, in the same folder. An existing name is never replaced. Several items: see [Batch rename](#batch-rename). |
| Delete | **Delete** | Del | The selected items, folders with everything in them. |
| Properties | **Properties** | Alt+Enter | One selected item: full path, type, size (for a folder: what is inside), modified time, permissions and owner. For a file, **Checksums (SHA-256, MD5)** reads it and shows both with **Copy**; paste the value you expect into **Expected** and it says **Match** or **No match** (case, spaces and a `sha256:` prefix do not matter). |
| Calculate size | right-click menu | | The selected folders' sizes in the Size column (`…` while counting, `≥` when a folder below could not be read), until the list is refreshed. |
| Disk use | right-click ▸ **Disk use of this folder**, or the **Disk use** tab | | See [Disk use](#disk-use). |
| Permissions | **Permissions** (host side only) | | See below. |
| Copy path | **Path** / **Copy path** | Ctrl+Shift+C | The full paths of the selection (one per line), or the folder's path when nothing is selected. |

- **Names**: a name is one part of a path. Empty names, `.`, `..`, `/`, control characters
  and leading or trailing spaces are refused (on Windows also `\ < > : " | ? *` and a final
  dot). The reason appears in the dialog, which stays open so you can fix the name; so does
  *… already exists*.
- **Delete** asks once, listing every item with its size; for a folder it counts what is
  inside (*2.4 MiB in 12 file(s) and 3 subfolder(s)*), then shows the total. Links are removed
  themselves; what they point to is never touched.
  - On this computer the items go to the **Recycle Bin** (the Trash on macOS and Linux). When it
    does not take one (a network drive, too large), the item stays, Telepad says why and asks
    before deleting it for good. **Shift+Del** deletes for good right away, after asking.
  - On a host there is no recycle bin: a delete there cannot be undone, and the dialog says so.
    The deletes of **Synchronize** are for good on both sides.
- **Permissions…** (host side, one or more items): the current mode as checkboxes (owner /
  group / others × read / write / execute) and as an octal number (`644`, `2775`); either
  one updates the other. **Also everything inside the folders** applies it to what is
  inside too: folders get the mode plus *x* wherever *r* is set (so they stay openable),
  files get its read / write bits, keep *x* only if they already had it, and never get
  setuid / setgid / sticky. Links are not changed. The permissions column shows setuid /
  setgid / sticky as `s` / `t`, like `ls -l`.
- **Undo** and **Redo** (Ctrl+Z / Ctrl+Y) in the top bar name what they will take back or do again:
  rename, new folder or file, permissions, moves inside one drive or file system, and deletes
  into the Recycle Bin (on macOS use **Put Back** in the Finder). Before anything changes, Telepad
  looks at the item: if it was changed since, if its old name is taken, or if a new folder is no
  longer empty, it refuses and says why. Nothing is ever replaced. Copies, moves to another drive
  or computer, and deletes for good cannot be undone. The list belongs to the open window: closing
  it forgets it. Every undo is in the history.
- **Errors**: when some items cannot be deleted or changed (for example *Permission
  denied*), the others are still done and a red list at the top of the window names each
  failed item; **Dismiss** hides it.
- Telepad never uses `sudo` here: only what the login user may change is changed.
- On a host **without SFTP** the host side's actions are disabled (*Needs SFTP on the
  host*); copying and this computer's side still work.

### Batch rename

Select several items and press **F2** (or **Rename**). The rules on top make the new names, and the
table shows old and new name of every item before anything changes.

| Rule | What it does |
|---|---|
| **Find** / **replace with** | Replaces every match; upper and lower case count as the same unless **Match case** is on. With **Regex** the text is a regular expression, and `$1` or `${1}` in the replacement is its first group. |
| **Letters** | Lower case or UPPER CASE |
| **Add before** / **add after** | Text around the name |
| **Date modified** | The day it was modified (UTC, as in the list), for example `2026-12-21` |
| **Number** | Counts the items in the order of the list, from a start number with a fixed number of digits |
| **Separator** | Stands between the name and a date or number (`_`) |
| **Also change the extension** | Off: the part after the last dot of a file stays as it is |

They are applied in this order. **Rename** works only when no name is in conflict; the **Note**
column says what is wrong: a name that is not possible, several items with the same new name, or an
item of that name that is not selected. Existing files are never replaced, and items may swap
names. If one item cannot be renamed, the others still are, and a red list names the failed ones.
Undo takes the whole rename back.

### Preview and Quick Look

**Preview** in the top bar of a file window opens a pane on the right that shows the item the keys
are on in the active pane, once the selection has rested on it for a moment. **Space** shows the
same item large in **Quick Look**; the arrow keys go on to the next or previous item, **Space** or
**Esc** closes it.

| Item | Shown |
|---|---|
| Text and code | The first 256 KiB with the editor's colours and its charset; select and copy as you like. **Load anyway** reads the rest, up to the editor's limit. |
| Markdown | Formatted: headings, emphasis, lists, code, tables, formulas. Links are shown with their address and never opened; pictures only by their text. |
| PNG, JPEG, GIF, WebP, BMP, SVG | The picture, scaled to fit, with its size in pixels. Pictures over 32 MiB wait for **Load anyway**; over 80 million pixels they are not shown. SVG loads nothing from outside the file. |
| zip, tar, tar.gz | The files inside, with their sizes |
| Folders | How many files and folders are in it, and the size of the files directly in it |
| Others (PDF, Office, video, programs) | Why there is no preview |

A file on a host is read only for Quick Look or while the pane is open, and a read stops when the
selection moves on. On this computer, **Open** opens the file with its app (never a program or a
script) and **Show in folder** shows it in the file manager; for a host's files both are off
(download them first). On a host without SFTP there is no preview.

### Tabs and the shelf

Each pane can hold several folders as **tabs**. The tab bar appears above the pane's path as soon
as it has more than one.

- **Ctrl+T** (or **New tab** on the right-click menu) opens the folder shown in a new tab;
  **Ctrl+Enter** (or **Open in new tab**) opens the selected folder in one. A middle click on a
  folder opens it in a tab behind the others.
- Click a tab to show it. Each tab keeps its own folder, selection, sort, filter and Back / Forward;
  shown again, its folder is listed again.
- **Ctrl+W** or a middle click on a tab closes it; the last tab of a pane stays. The tab's
  right-click menu has **Pin** / **Unpin**, **Move left** / **Move right** and **Close**. Pinned
  tabs stay at the front and cannot be closed.
- The tabs are saved with the workspace and come back with it.

The **shelf** collects files and folders from different folders, file windows and computers.
**Add to shelf** on the right-click menu (Ctrl+Shift+A) puts the selection on it. The **Shelf** tab
of the panel at the bottom lists each item with its computer and folder; **×** takes one off,
**Clear shelf** empties it. **Copy all to the left / right folder** copies everything into that
pane's folder, like a paste: files that exist bring the usual question, items that are gone are
named in the transfer's errors and skipped. The shelf never changes or moves the originals, and it
is emptied when Telepad closes.

### View: details, icons, groups

**View** in a pane's toolbar chooses how its folder is shown:

- **Show as**: **Details** (the table) or **Icons**. In the icons view the size is set in the menu
  (64 to 192 pixels) or in finer steps with Ctrl + mouse wheel, and the arrow keys go in all four directions; everything else
  (selecting, dragging, right-click, keys) works as in the table. It has no column filters; the
  **filter** box above the list works in both.
- **Groups**: by **Type** (folders, documents, pictures, code …), **Date modified** (today,
  yesterday, last 7 days …) or **Size**. A click on a group's title folds it in or out.
- **Columns** (details): Size, Modified, Permissions and, on a host, Owner. **Sort by** (icons); the
  table is sorted by a click on a column's title.
- **Thumbnails of pictures** (icons): PNG, JPEG, GIF, WebP, BMP and SVG, made in the background
  only for what is on screen. On this computer they are on, for pictures up to 32 MiB. For a host
  they are off until you switch them on, for that host only: each picture up to 4 MiB is read over
  SFTP. A host without SFTP has none (*Needs SFTP on the host*), nor has the inside of an archive.

Each kind of file has its own icon: documents, pictures, audio, video, archives, code and settings,
scripts, databases, keys and certificates, programs.

View, icon size, sort, groups and columns are **remembered for the folder**. A folder without a view of
its own takes that of the nearest folder above it, so a choice made in `/srv` holds for everything
below. **Reset to default** clears it for the folder and those below. Telepad remembers 200 folders per
computer; the ones changed longest ago are forgotten first.

### Archives

Zip, tar and tar.gz files (recognised by their content, whatever their name) can be opened like a
folder, extracted and created.

- **Open**: double-click a `.zip`, `.tar`, `.tgz` or `.tar.gz`, or right-click any file ▸ **Open as
  folder**. A bar above the list shows the archive and the folder inside it; the list is
  read-only (renaming, deleting, editing and pasting into it are switched off: *Inside an archive:
  extract first*). Double-click folders to go in; Backspace goes up, and at the top closes the
  archive (or **Close** on the bar).
- **Extract**: **Extract here** (the folder the archive is in), **Extract to the left / right
  pane**, or **Extract to…** (a folder of this computer). With items selected only they are
  extracted, folders with everything in them; with nothing selected, everything shown. F5 and
  dragging items to the other pane extract them there. On a closed archive the same items of the
  right-click menu extract all of it.
- **Compress…** (right-click a selection): a `.zip` or `.tar.gz` next to the selection. Links are
  left out and listed; the archive is written through a `.telepad-part` file and never replaces a
  file.
- **While it works**, the pane shows what is being done with progress (or a spinner) and
  **Cancel**; the other pane and the rest of Telepad stay usable.
- **Safe extraction**: absolute paths, `..`, links (Telepad never creates links; those leading
  outside are named as such), device files and names this side cannot store (on Windows e.g.
  `con:x`) are not written and are listed with the reason. An entry compressed more than 1000:1,
  more bytes than an entry declared, or more than 64 GiB in all stops it (zip bombs). Files that
  exist bring one question for all of them: **Overwrite**, **Skip them**, **Newer only** or
  **Cancel**. Every file goes through `.telepad-part` first.
- **Encrypted zips** (ZipCrypto or AES) ask for the password when extracting. It is used for that
  extraction only and never stored or logged; a wrong one asks again.
- **On a host** the archive is copied to this computer over SFTP first (the size is shown with the
  progress), and extracted files go back over SFTP; no command runs on the host. On a host without
  SFTP archives are switched off (*Needs SFTP on the host*). The copies are deleted when the window
  or Telepad closes. 7z, RAR and changing an archive in place are not supported.

### Disk use

The **Disk use** tab of the panel at the bottom shows what takes the room below a folder. Nothing
is counted until you click **Scan**; while it runs it shows the items counted so far and
**Cancel**.

- The table lists the folder's folders and files, largest first, with their size, a bar with
  their share and the number of files. A folder holding more than 50 files shows the largest 50
  and sums the rest into one row (*120 more files*).
- **Double-click** a folder to go into it; the path above the table goes back up. Double-click a
  file (or **Show in the pane** on the right-click menu) to show it in its pane, selected.
- **Not complete**: folders that cannot be read are counted and named in the Note column, and the
  line above the table says the size is *at least* this. Cancel, 5 minutes and 2 million items
  also end a scan early, and it says so.
- Links are counted but never followed, and other drives / file systems are not entered (on a
  host `/proc` and `/sys` are skipped too).
- **On a host** the scan is one read-only `sh` command at low priority (`find` and `stat`; the
  folder is passed as data), so it also works on a host without SFTP. A host whose `stat` is not the
  GNU / BusyBox one (macOS) is scanned over SFTP instead. **Checksums** use `sha256sum` / `md5sum`
  on the host, else the file is read over SFTP; no `sudo` either way.

### Search

**Ctrl+Shift+F** in a pane (or the **Search** tab of the panel at the bottom) searches the pane's
folder and every folder below it.

- **On this computer** the results follow the typing: a short pause after the last letter starts
  the search, and a new letter stops the one before it. **On a host** nothing is searched until you
  click **Search** or press Enter.
- Results come in while it runs. **Cancel** stops it; it also ends by itself after 2 minutes or at
  2000 results, and the line under the box says so, with the number of folders that could not be
  read (they are skipped, not an error).
- **What you can type** (combine as many as you like; everything must match):

| Type | Finds |
|---|---|
| `report` | Names that contain it (case does not matter); several words must all be in the name |
| `*.log`, `img_????.jpg` | The whole name against the pattern: `*` any text, `?` one character |
| `type:image` | `folder`, `document`, `image`, `audio`, `video`, `archive`, `code`, `app` (several with `;`) |
| `ext:pdf;docx` | Those extensions |
| `size:>10mb`, `size:<1kb`, `size:1mb..10mb`, `size:large` | Files of that size (`empty`, `tiny`, `small`, `medium`, `large`, `huge`, `gigantic`) |
| `dm:today`, `dm:yesterday`, `dm:7d`, `dm:12h`, `dm:2w`, `dm:2026-11`, `dm:>2026-01-01` | Modified then (UTC days, as the lists show) |
| `file:`, `folder:` | Files only / folders only (`folder:logs` = folders named like `logs`) |
| `content:"due date"` | Text files that contain it, with the first matching line |

- A mistake in a filter is explained under the box (*sise: is not a filter …*) and nothing runs.
- **Content** is searched in files up to 8 MiB; larger and binary files are skipped and counted.
  On a host, content results show no size or date.
- **Links are not followed**, the search stays on the drive / file system it started on, and on a
  host `/proc` and `/sys` are skipped. On a host it is one read-only `sh` command at low priority,
  without `sudo`; what you typed is passed to it as data and never becomes part of the command.
- **Double-click** a result to show its folder with it selected. Its right-click menu has **Show in
  its folder**, **Open in the editor** (files), **Copy to the left / right folder** and **Add to
  shelf**; the column header menu filters, sorts and exports the results. On a host without SFTP
  the editor and the copy are switched off (*Needs SFTP on the host*); searching works.

### Move, copy, paste and duplicate

Files and folders can be copied and moved within a pane, between the panes, and between the file
windows of different hosts (the data then runs through this computer).

| Action | Key | What it does |
|---|---|---|
| **Copy** / **Cut** | Ctrl+C / Ctrl+X | Remembers the selection; cut items look faded. Their paths also go to the clipboard as text. |
| **Paste** (toolbar, menu) | Ctrl+V | Copies them (after Cut: moves them) into the folder shown. Files copied in the system's file manager, or their paths, can be pasted too. |
| **Duplicate** | Ctrl+D | A copy beside the original: `name - Copy.txt`, then `name - Copy (2).txt` |
| **Move to the right / left** | Shift+F5 | Moves the selection to the folder of the other pane |
| **Move to new folder…** | | Creates a folder here and puts the selection into it |

- **Dragging**: onto the other list copies into its folder; onto a folder (or **..**) goes into
  that one. Drag with the right button, or hold Alt while dropping, to choose **Copy here** or
  **Move here**; within one pane Telepad always asks.
- **From the file manager** (Explorer, Finder): drop files and folders on a list or on a folder in
  it to upload or copy them there.
- **A move never loses a file**: on one drive or file system it is a rename. Everywhere else the
  original is deleted only after its copy is complete and has the right size. What is skipped,
  fails or is cancelled stays where it was, and a folder stays while something is left in it. Links
  are not moved to another drive or computer.
- **Existing files** bring the same question as a copy. A folder that exists is filled up, not
  replaced. A folder cannot be put into itself.
- Moving **folders** to, from or on a host asks once more before it starts.
- Between two computers the Transfer settings apply (text mode, new and updated only, excluded
  folders). Inside one computer everything is taken as it is.
- On a host all this uses SFTP only; no command runs there. On a host without SFTP it is switched
  off (*Needs SFTP on the host*).
- Progress, Cancel and errors are in the transfer panel, and each move and copy is in the history of
  the hosts involved.

### Keys in a file window

The keys act on the active pane: the one whose title is coloured, at first the left one. A
thin frame marks the row the keys are on. While you type in a field, or a dialog or menu is
open, they do nothing to the files. On macOS use Cmd for Ctrl.

| Key | What it does |
|---|---|
| Tab | The other pane |
| Up / Down, Page Up / Page Down, Home / End | Move and select that row |
| the same with Shift | Extend the selection |
| the same with Ctrl | Move without changing the selection |
| Ctrl+Space | Add or remove the row |
| Ctrl+A | Select everything shown |
| letters | Jump to the next name that starts with them; the same letter again goes to the next one |
| Enter | Open the folder, or the file in the editor |
| Backspace, Alt+Up | Up one folder; the folder you left is selected |
| Left / Right | In the icons view: the file beside it |
| Ctrl+mouse wheel | In the icons view: larger / smaller icons |
| Alt+Left / Alt+Right | Back / forward |
| Ctrl+L | Type a path |
| Ctrl+F | Type in the filter; Down or Enter goes back to the list |
| Esc | Clear the filter, then the selection |
| F5 / Shift+F5 | Copy / move the selection to the other pane |
| Ctrl+C / Ctrl+X / Ctrl+V | Copy / cut / paste |
| Ctrl+D | Duplicate |
| Space | Quick Look; Space or Esc closes it, the arrows go on |
| Ctrl+T / Ctrl+W | New tab / close the tab |
| Ctrl+Enter | Open the folder in a new tab |
| Ctrl+Shift+A | Add to the shelf |
| Ctrl+Shift+F | Search below the folder |
| F6, Ctrl+R | Refresh |
| F2 / F4 / Del | Rename (several items: batch rename) / edit / delete |
| Shift+Del | Delete for good, not into the Recycle Bin |
| Ctrl+Z / Ctrl+Y | Undo / redo the last operation |
| F7, Ctrl+Shift+N | New folder |
| Alt+Enter | Properties |
| Ctrl+Shift+C | Copy the path |

### Compare, Synchronize, Diff and Transfer settings

The top bar of a file window has four tools that work between the two panes:

- **Compare** marks every entry of both panes against the same name in the other pane:
  a plus: only on this side (green); an up caret: newer on this side (blue), with a grey
  down caret on the older copy; not-equal: same time but another size (amber); equals: the
  same (grey). Times within 2 seconds count
  as the same. **Hide identical** leaves only what differs; clicking **Compare** again
  shows the plain lists. It compares the two folders shown, not the folders inside.
- **Synchronize…** makes one folder match the other:
  - **Left → right**, **Right → left** or **Both ways (newer wins)**;
  - **Also the folders inside (recursive)**; without it only the files of the two folders;
  - **Delete files the source does not have** (off by default, not for both ways).
  **Preview** compares the folders and lists every copy (→ / ←, *copy* or *replace*) and
  every delete (in red) before anything happens; **Synchronize** then runs exactly that:
  one transfer each way in the transfer panel (existing files are replaced without a
  question, the preview showed them) and the deletes, all in the history. One way without
  *New and updated files only*, a file that differs is copied even when the target is
  newer. Links are never followed or copied; folders in **Exclude folders** stay out.
  Needs SFTP on the host.
- **Diff** opens a file of each pane side by side in the [editor](#editor), like a git diff:
  lines only in the left file are red with a **-** in the gutter (deleted), lines only in the
  right file green with a **+** (added), equal lines in the normal colours; a changed line
  shows as **-** on the left and **+** on the right. The bar counts *n added, m deleted*.
  **Sync scroll** (on by default) keeps the two sides at the matching lines while you
  scroll either one. Select one file in each pane, or one file whose name is also in
  the other pane. Both sides can be edited and each has its own **Save** (with the usual
  changed-on-disk check); **Close compare** goes back to normal tabs. Binary files and
  files over the editor's size limit say so instead.
- **Transfer settings…** (kept per host): 
  - **Mode**: **Default** copies known text files (`.txt`, `.conf`, `.sh`, `.php`, `.json`,
    `Dockerfile` …) as text and everything else as is; **Text** copies every file as text;
    **Binary** never changes a byte. As text, line endings become the target's: CRLF on
    this computer when it runs Windows, LF on hosts. A file with a NUL byte or over 64 MiB
    is always copied as is. scp and rsync always copy bytes as they are.
  - **New and updated files only**: an existing file is replaced only when the copied one
    is newer, without the overwrite question (rsync: `--update`).
  - **Exclude folders**: names or patterns with `*` and `?`, separated by `;` (for example
    `node_modules; .git; dist`); such folders are never copied, also inside copied folders
    (rsync: `--exclude`).
  - **Verify after the copy** (off): compares the SHA-256 of both sides of every copied file. On
    a host `sha256sum` makes it, or the file is read back over SFTP. A difference is an error
    that names the file, and **Retry** copies it again. A move deletes the original only after
    its copy was found the same. scp and rsync copies are not verified.
  - **Small files at once** (3, up to 6): files under 1 MiB go over this many SFTP connections,
    which is much faster on a slow line. Each is an SSH login of its own; all copies of a window
    together open at most 5 more than one each.
  They apply to Upload / Download, drag and drop, F5 and Synchronize.

### Transfer history

![The History tab of a file window](images/files-history.png)

In the picture (one upload done):

- **History (_n_)** next to **Transfers**.
- **Filter**, **All / Uploads / Downloads**, **Not done only**.
- **Export…** (CSV of the lines shown) and **Clear…**.
- One line per action: time (UTC), what → where, result, size, duration, method.
- Show the local folder of a transfer in the file manager.

The transfer panel at the bottom of a file window has two tabs: **Transfers** (what runs
now) and **History (_n_)**: everything Telepad copied or changed on this host, also in
earlier sessions — newest on top.

| Line | Shows |
|---|---|
| Uploads / downloads | time (UTC), direction, what → where (hover for every path), done / failed / cancelled, size, duration, method (SFTP, `scp -O`, rsync), skipped and failed files with the reason |
| File operations | New folder / New file, Rename, Delete (each path), Permissions (mode), editor **Save**; "(this computer)" for the local side |

**Filter** (any words), **All / Uploads / Downloads**, **Not done only** (failed and
cancelled), **Export…** (the lines shown as CSV; a text cell starting with `=`, `+`, `-`
or `@` gets a leading `'` so a spreadsheet shows it instead of running it as a formula), **Clear…** (asks first; this host's
lines only). The folder button of a transfer line shows its local folder in the system's
file manager.

```mermaid
flowchart LR
    act["Upload / Download,<br/>New, Rename, Delete,<br/>Permissions, Save"] --> done["Finished<br/>(done / failed / cancelled)"]
    done --> win["History tab<br/>of the file window"]
    done --> db[("history.db<br/>next to telepad.db")]
    db --> win
```

The history is kept in **`history.db`** next to `telepad.db` (`--history <path>` /
`TELEPAD_HISTORY` for another file): the last 90 days, at most 50 000 lines (older ones go
when Telepad starts). It holds paths, sizes and results only — never file contents,
passwords or keys. If the file cannot be written, Telepad says so in the status bar and
keeps working without history.

### Editor

![The editor with the find bar open](images/editor.png)

**Edit** / F4 or a double-click on a file opens it in the host's **Editor** window, which
looks and works like VS Code. One editor window per file window: each file is a tab, files
of this computer and of the host side by side (the tab's icon says which; hover it for the
full path). Opening a file that already has a tab switches to it.

- **Open…** (#204; the toolbar button, or **Ctrl+O** in the VS Code style) opens another file without going back to
  the file window: a dialog lists the folder of the file you are editing on the same side —
  the host, or this computer — with a path box (type a folder or a file path, Enter), a parent
  button, a name filter, folders first. Double-click a folder to enter it, a file to open it as
  a new tab (or **Open**). The file window's own folders do not move. Host files need the
  host's SFTP, like the editor itself.

- **Refused files** show the reason in their tab instead of the text: binary files and files
  over 10 MiB (download them instead). **Close tab** closes it. A text file that is not UTF-8
  opens as **Windows-1252** with a yellow line saying so; if characters look wrong, use
  **Reopen with Encoding** (below).
- **Look**: light or dark with Telepad's theme, line numbers, the line with the cursor
  highlighted, monospace font, colours by language. The language comes from the file name
  (`.sh`, `.yml` / `.yaml`, `.json`, `.toml`, `.ini` / `.conf` / `.cnf`, `.env`, `Dockerfile`,
  nginx files (`nginx.conf`, files under `/nginx/`), `.py`, `.js`, `.ts`, `.php`, `.sql`,
  `.md`, `.tex` / `.sty` / `.cls` / `.bib`, `.rs`), else from a `#!` first line (`#!/bin/sh`); the status bar's language menu
  changes it. Files over 2 MiB are shown without colours.
- **Markdown** (#327): a `.md` file (or any tab whose language is set to Markdown) has three buttons beside its path:
  - **Code** — the text, as every file opens;
  - **Preview** — formatted: headings, emphasis, lists, task lists, quotes, code, tables. It shows the text of the
    tab, changes not saved yet included, and is only for reading: arrow keys, PgUp / PgDn, Space, Home and End
    scroll it. **Find**, **Replace**, **Go to line** and **Insert a file** go back to the code;
  - **Side by side** — the code on the left, the preview on the right; the preview follows a moment after you stop
    typing. Scrolling one half moves the other to the same place (**Sync scroll** switches that off); drag the line
    between them to change their widths. In a window too narrow for both, only the code is shown and a line says so.

  **Ctrl+Shift+V** goes to the preview and back in every shortcut style. Each tab keeps its view while it is open.
  Links are shown with their address and never opened, pictures only by their text: nothing is loaded from the
  internet. **Save** works in every view.

  ![A Markdown file side by side: the code on the left, its preview on the right](images/editor-markdown.png)
- **Formulas** (#328) in LaTeX notation are drawn in the preview: `$…$` in the text, `$$…$$` on a line of their own.
  A price stays a price ("between $5 and $10"). A formula that cannot be drawn (a mistake, a command of your own, very
  long) is shown as its source; hover it for the reason. One wider than the page scrolls sideways.

  ![Formulas in a Markdown file and in its preview](images/editor-formulas.png)

- **LaTeX** (#328): `.tex` files have colours and the same three buttons. The preview is a **simplified view, not the
  printed page**: title, sections, paragraphs, emphasis, lists, simple tables, verbatim text and formulas. Pictures and
  other files are named, never opened; references show their label; a command or environment Telepad does not know is
  shown as its source. Nothing is run and no LaTeX installation is needed.

- **Tabs**: a tab with changes that are not saved shows **●**; **×** (or a middle click,
  or Ctrl+W) closes it. **Right-click** the text for Undo, Cut, Copy, Paste, Find and Go to line with
  their keys.
- **Status bar**: *Saved* / *Not saved* / *Saving…*, then `Ln 12, Col 5` (and how many
  characters are selected), the indentation (*Spaces: 2* or *Tab size: 4*, found in the file),
  the language, the line endings (**LF** or **CRLF**) and the encoding (**UTF-8**, **UTF-8
  with BOM**, **UTF-16 LE**, **Windows-1252**, …).
- **Line endings** (#203): click **LF** / **CRLF** ▸ *Select End of Line Sequence*: **LF**
  (suggested; Linux, macOS and most tools) or **CRLF** (Windows). The tab shows *Not saved*;
  **Save** writes every line with the chosen ending. A file that had both shows a hover note
  and is saved with the one it had most of.
- **Encoding** (#203): click the encoding (each opens a searchable list):
  - **Reopen with Encoding** reads the file again from disk / the host as the encoding you
    pick (UTF-8, UTF-16 LE / BE, ISO-8859-1, Windows-1250 … 1258,
    ISO-8859-x, KOI8, Shift_JIS, GBK, Big5, EUC-KR, …). With unsaved changes it asks first:
    **Discard and reopen** or **Keep editing**.
  - **Save with Encoding** sets the encoding the next **Save** writes (also **UTF-8 with
    BOM**; UTF-16 is written with its byte order mark). The tab shows *Not saved*. If the
    text has characters that encoding cannot store, Save is refused and the red line names
    each one (*line 3, column 9 '€'*) — nothing is replaced with `?`; pick another encoding
    or change those characters.
  - UTF-8 and UTF-16 files with a byte order mark are recognised by it; other files are read
    as UTF-8, else as Windows-1252.
- **Colour scheme** (#183): the scheme's name in the status bar (also of the Portainer stack
  editor, and ☰ ▸ **Editor colours**) picks the editor's colours for every
  editor: **Follow app theme** (the default: Dark Modern in the dark theme, Light Modern in the
  light one), **Dark Modern**, **Dark (Visual Studio)**, **Light Modern**, **Light (Visual
  Studio)**, **Monokai**, **Solarized Dark**, **Solarized Light**, **Red**, **Tomorrow Night
  Blue**, **Quiet Light** or **High Contrast**. It sets the background, text, line numbers,
  current line, selection, find matches and syntax colours; the choice is saved. Colours that
  were too faint in the original themes are a little stronger, so text stays readable.
- **Language** (#183): the language in the status bar (YAML, Shell, …) chooses the syntax colours of the tab;
  **Auto detect** goes back to the language found from the file name and first line. Only the
  colours change, never the file.

  ![The colour scheme list](images/editor-schemes.png)

  ![The same compose file in Monokai](images/editor-monokai.png)
- **Indentation** (#182): click *Spaces: 4* in the status bar:
  - **Indent using spaces** / **Indent using tabs** and **Size** change only what Tab and Shift+Tab insert and how wide a tab is drawn; the text stays as it is.
  - **Size 2** / **4** / **8**, or **Other size…** for any size from 1 to 16 (#201). A file indented
    with another size, e.g. 3 spaces, opens as *Spaces: 3* and keeps it.
  - **Convert indentation to spaces / to tabs** rewrites the leading whitespace of every line
    (only the selected lines when text is selected); a rest that is not a whole level (6 spaces
    at size 4) stays as spaces.
  - **Re-indent to 2 / 4 / 8** rescales every indentation level (4 → 2 halves it, 2 → 4
    doubles it); text after the indentation is never touched.
  - Conversions mark the tab *Not saved* and are undone with Ctrl+Z; nothing is written before
    Save. YAML files cannot use tabs (not valid YAML), so those choices are off there.

  ![The indentation menu of a YAML file indented with 3 spaces: the sizes, converting and re-indenting; tabs are off](images/editor-indent.png)

- **Keyboard shortcuts** (#205): the style's name in the status bar picks the shortcut style for every editor: **VS Code** (the default),
  **Sublime Text**, **JetBrains**, **Notepad++**, **Emacs** or **nano**; the choice is saved.
  **Show all shortcuts** (or the style's help key, e.g. Ctrl+G in nano, Ctrl+K Ctrl+S in VS Code)
  lists the keys of the chosen style in a searchable table. Two-key shortcuts such as Emacs'
  **Ctrl+X Ctrl+S** show the first key in the status bar (*Ctrl+X –*) until the second; Esc
  cancels. In Emacs and nano the mark (**Ctrl+Space**, **Alt+A**) makes moving the cursor
  select (*Mark set* in the status bar; the same key or Esc unsets it). *Cut / copy line*
  takes the selection, or the whole line when nothing is selected. Keys a style does not use
  type as usual; copy and paste in the find bar and dialogs always use Ctrl+C / Ctrl+V.
  Modal styles (Vim, Helix) are not offered.

| Command | VS Code | Sublime Text | JetBrains | Notepad++ | Emacs | nano |
|---|---|---|---|---|---|---|
| Save | Ctrl+S | Ctrl+S | Ctrl+S | Ctrl+S | Ctrl+X Ctrl+S | Ctrl+S |
| Save as / write out | Ctrl+Shift+S | Ctrl+Shift+S | Ctrl+Shift+S* | Ctrl+Alt+S | Ctrl+X Ctrl+W | Ctrl+O |
| Open another file | Ctrl+O | Ctrl+O | Ctrl+Shift+N | Ctrl+O | Ctrl+X Ctrl+F | Ctrl+Shift+O* |
| Insert a file | Ctrl+Shift+I* | Ctrl+Shift+I* | Ctrl+Shift+I* | Ctrl+Shift+I* | Ctrl+X I | Ctrl+R |
| Close tab | Ctrl+W, Ctrl+F4 | Ctrl+W, Ctrl+F4 | Ctrl+F4 | Ctrl+W | Ctrl+X K | Ctrl+X |
| Find | Ctrl+F | Ctrl+F | Ctrl+F | Ctrl+F | Ctrl+S | Ctrl+W, Ctrl+F |
| Replace | Ctrl+H | Ctrl+H | Ctrl+R | Ctrl+H | Alt+% | Alt+R, Ctrl+\ |
| Find next | F3 | F3 | F3 | F3 | F3* | Alt+W, F3* |
| Find previous / search backward | Shift+F3 | Shift+F3 | Shift+F3 | Shift+F3 | Ctrl+R | Ctrl+Q, Ctrl+B |
| Go to line | Ctrl+G | Ctrl+G | Ctrl+G | Ctrl+G | Alt+G G, Alt+G Alt+G | Alt+G, Ctrl+_ |
| Go to matching bracket | Ctrl+Shift+\ | Ctrl+M | Ctrl+Shift+M | Ctrl+B | Ctrl+Alt+F | Alt+] |
| Cut line / selection | Ctrl+X | Ctrl+X | Ctrl+X | Ctrl+X, Ctrl+L | Ctrl+K, Ctrl+W | Ctrl+K |
| Copy line / selection | Ctrl+C | Ctrl+C | Ctrl+C | Ctrl+C | Alt+W | Alt+6 |
| Paste | Ctrl+V | Ctrl+V | Ctrl+V | Ctrl+V | Ctrl+Y | Ctrl+U |
| Copy all | Ctrl+Shift+C* | Ctrl+Shift+C* | Ctrl+Shift+C* | Ctrl+Shift+C* | Ctrl+Shift+C* | Ctrl+Shift+C* |
| Delete line | Ctrl+Shift+K | Ctrl+Shift+K | Ctrl+Y | Ctrl+Shift+L | Ctrl+Shift+Backspace | Alt+Delete |
| Undo | Ctrl+Z | Ctrl+Z | Ctrl+Z | Ctrl+Z | Ctrl+/, Ctrl+X U | Alt+U |
| Redo | Ctrl+Y, Ctrl+Shift+Z | Ctrl+Y, Ctrl+Shift+Z | Ctrl+Shift+Z | Ctrl+Y | Ctrl+? | Alt+E |
| Select all | Ctrl+A | Ctrl+A | Ctrl+A | Ctrl+A | Ctrl+X H | Ctrl+Shift+A* |
| Set / unset mark (select by moving) | — | — | — | — | Ctrl+Space | Alt+A, Ctrl+6 |
| Start of line | Home | Home | Home | Home | Ctrl+A | Ctrl+A |
| End of line | End | End | End | End | Ctrl+E | Ctrl+E |
| Preview / back to the code (Markdown, LaTeX) | Ctrl+Shift+V | Ctrl+Shift+V* | Ctrl+Shift+V* | Ctrl+Shift+V* | Ctrl+Shift+V* | Ctrl+Shift+V* |
| Keyboard shortcuts (this list) | Ctrl+K Ctrl+S | F1* | F1* | F1* | Ctrl+H B | Ctrl+G |

\* = that editor has no default for the command; Telepad's choice.

Also in every style: Enter / Shift+Enter in the find bar for the next / previous match, Esc to
close the find bar (back to the text with the match selected), Tab / Shift+Tab to indent /
outdent the selected lines.

- **Save as** opens the folder dialog of **Open…** with a **File name** box (a name in the folder
  shown, or a full path); an existing file is replaced only after **Replace**. The tab then
  edits the new file. **Insert a file** picks a file in the same dialog and puts its text in at
  the cursor (replacing a selection); the tab shows *Not saved*.

- **Find / replace**: **Aa** match case, **ab** whole word, **.\*** regular expression;
  every match is highlighted, the current one stronger, with *3 of 12*. **Replace** replaces
  the current match and goes to the next; **Replace all** replaces every match (*12
  replaced*). With **.\*** the replacement may use `$1`, `$2`… for the groups (`$2_$1` swaps
  `APP_ENV` to `ENV_APP`; `$$` is a `$`). An invalid expression says why in red.
- **Line endings and encoding are kept**: a CRLF file is saved with CRLF, an LF file with LF,
  a byte order mark stays, and so does the presence or absence of a newline at the end. A
  file with both kinds of line endings is saved with the more common one (hover **CRLF** /
  **LF** to see it).
- **Saving** writes the text to `<name>.telepad-part` next to the file, gives it the file's
  permissions (and owner, when the login may set it), then puts it in place of the file:
  a failed save never leaves half a file. A link is followed: the file it points to is
  saved, the link stays. If the folder cannot be written, the red line under the path says
  so (*Cannot write a temporary file in /etc: Permission denied*); the text stays in the tab.
- **Changed meanwhile**: before writing, Telepad checks that the file's size and time are
  still what it loaded. If someone changed it on the host (or another program on this
  computer), a yellow box says so with its size and time now:
  - **Overwrite** — save your text anyway;
  - **Reload** — discard your changes and load the file as it is now;
  - **Show diff** — the lines that differ (`−` in the file now, `+` your text, unchanged
    runs folded);
  - **Keep editing** — close the box (Save asks again).
- **Unsaved changes**: closing a tab, the editor window, the file window or Telepad itself
  while a tab has changes asks first: **Save** (the window closes when the saves are done;
  a save that fails keeps it open), **Don't save**, or **Cancel**. When Telepad itself was
  closing, close it again after answering.
- Editing on the host needs SFTP: on a host without it, only this computer's files open.

## Authorized keys (list, add, revoke)

**Authorized keys** in the sidebar shows who can log in to
your hosts with an SSH key, and gives someone SSH access to many hosts at once, or takes it
away, using the access Telepad already has. It reads and changes only the
`~/.ssh/authorized_keys` file of the user Telepad logs in as on each host (no `sudo`).

When the page opens, Telepad reads that file on every SSH host (read-only, in parallel);
**Refresh** reads them all again, the small ↻ next to a server only that one. The page has
five tabs; **My keys** is about the keys on this computer (see
[My keys](#my-keys-this-computer)), and **All accounts** lists, read-only, the keys of every
account with a home folder on every host, from the security read (every 6 hours; other
accounts need root or the security read helper, see
[Security](#security-findings-read-access-iocs-hunt)): host, account, shell (amber for an
account without a login shell), type, fingerprint, comment, options, file, and whether the key
is approved (**NEW** in red when it is not). Double-click opens the host's findings. Add /
revoke still changes only the login user's file.

**Groups.** A `#` comment line names the group of the keys below it, until the next comment
line (blank lines do not end a group; with several comment lines in a row, the last one is
the name). Keys with no comment above them are in **No group**, so you can see which keys
are not grouped yet. Example (made-up keys):

```
ssh-ed25519 AAAA…  backup-job          ← No group
# maintainer
ssh-ed25519 AAAA…  ana@example.com     ← maintainer
ssh-ed25519 AAAA…  budi@example.com    ← maintainer

# developer
ssh-ed25519 AAAA…  citra@example.com   ← developer
```

![Authorized keys by server: web-01's keys with their groups; the login keys cannot be revoked](images/authorized-keys.png)

- **By server**: the servers on the left with their number of keys (**no file** when there
  is no `authorized_keys`, **failed** with the reason on hover when the host could not be
  read). Pick one to see its keys: type, comment, SHA256 fingerprint and options
  (`from=`, `command=` …). The key Telepad itself logs in with is marked
  **Telepad logs in with this key** and cannot be revoked (also when only the private key
  file exists: Telepad then reads the public key from it). After the host's
  [Log info](#log-info-ssh-logins) page was read, the key sshd actually accepted for
  Telepad is marked **last used by Telepad**. A red **Revoke** removes that key
  from this server; the green **Add key** opens Add / revoke with this server ticked. Keys
  are shown under their group headings when the file has groups. The yellow **Edit file**
  opens the server's `~/.ssh/authorized_keys` in the [editor](#editor) (its file window
  connects first if needed), with a warning that removing or breaking the key Telepad logs in
  with locks you out; it is written only when you click **Save**, and the list is read again
  after saving.
  Older key types (e.g. `ssh-dss`) are listed but not managed; lines that are not keys are
  counted and left alone.
![Authorized keys by public key: each key, its group and on how many servers it is](images/authorized-by-key.png)

- **By public key**: every key found, grouped by fingerprint, with its comments, its
  group(s) and the number of servers that have it (the filter also matches group names). Click it to see those servers, each with a red
  **Revoke**, and **Revoke on all _N_ servers** (not the servers Telepad logs in to with
  it). The green **Add to server…** opens Add / revoke with the key filled in, to tick more
  servers.
- **Add / revoke**: the form below. Every shortcut above opens it with the key and the
  servers filled in and the confirmation waiting; nothing changes until you type the word.

After a run, the changed servers are read again, so the lists show the result.

1. Paste one public key (Ctrl+V): the single line from a `.pub` file, for example
   `ssh-ed25519 AAAAC3Nza… alice@example.com`. Telepad shows its type, its SHA256
   fingerprint (the same as `ssh-keygen -lf`) and its comment, or why it is not a valid
   key. Private keys, several lines and keys with options (`from=`, `command=`) are refused.
   **Group (for Add)**: type a group name or pick one found on your hosts. Add puts the key
   at the end of that group's block, or at the end of the file under a new `# name` line
   when the group does not exist yet. Empty: the key goes before the first comment line
   (or at the end when there is none), so it stays in **No group**. Revoke ignores it.
2. Tick the hosts. **Select all** ticks every host the filter shows (click again to clear
   them); the filter box narrows the list by name, address, description or OS. RDP-only
   hosts are listed but cannot be ticked. The number of selected hosts is shown.
3. Click **Add key** or **Revoke key**. Telepad lists the key and every selected host;
   type `add` or `revoke` and press Enter (or the button) to start, or **Cancel**.
4. The hosts are done in parallel; each shows its result:
   - **added** / **already present (not changed)** for Add,
   - **removed** / **not present (not changed)** for Revoke,
   - **refused** — an RDP-only host, or the key Telepad itself logs in with (revoking it
     would lock Telepad out of that host),
   - **failed** with the reason (host down, `~/.ssh` not writable, …).

   The status bar sums it up when all hosts are done.

**Typical jobs**

- *A new colleague*: **Add / revoke**, paste their `.pub` line, Group *Developers*, tick the
  servers (or **Select all** after filtering, e.g. `web`), **Add key**, type `add`.
- *Someone leaves*: **By public key**, find their comment, click it, **Revoke on all N
  servers**, type `revoke`. Servers Telepad logs in to with that key are refused, so you
  cannot lock Telepad out.
- *Which servers can this key reach?* **By public key** and the number of servers; click
  the key for the list.
- *Tidy up a file by hand*: **By server ▸ Edit file**, edit in the [editor](#editor), Save.

Add creates `~/.ssh` (mode 700) and `authorized_keys` (mode 600) when they are missing
and never adds a key twice. Revoke removes every line with that key, whatever its comment
or options. Other lines are never touched, and the file is rewritten through a temporary
copy, so a failure leaves it as it was.

### My keys (this computer)

![My keys: the key pairs on this computer](images/my-keys.png)

In the picture (a key selected):

- **Generate key pair…** and **Import…** (a key file in another format) at the top.
- The keys found in `~/.ssh` and the hosts' IdentityFiles (click one).
- Its details on the right: type, format, passphrase, fingerprint, comment, which hosts log
  in with it and where it is authorized.
- **Copy public key**, **Open folder**, **Add to hosts…**, **Convert / export…**

The **My keys** tab lists the key pairs on this computer: every private key in `~/.ssh`
and every **IdentityFile** of your hosts (one that is missing is listed with the reason).
`known_hosts`, `config`, `authorized_keys`, `.pub` and other files that are not keys are
skipped. Nothing on this tab runs on a host.

| Column / field | Shows |
|---|---|
| File, Type | the file name; Ed25519, ECDSA P-256 / P-384 / P-521, RSA with its size, DSA (legacy) |
| Format | OpenSSH, PuTTY PPK v2 / v3, PEM (PKCS#1 / SEC1), PKCS#8 (plain / encrypted), DER, PKCS#12, JWK, OpenPGP |
| Passphrase | whether the file needs one to be used |
| Detail (right) | path, fingerprint (`SHA256:…`, as `ssh-keygen -lf`), comment, whether the `.pub` is next to it, when it changed, which hosts **log in** with it (IdentityFile) and where it is **authorized** (from the lists of this page), a warning when others can read it (macOS / Linux) |

Buttons for the selected key: **Copy public key** (only the public line ever goes to the
clipboard), **Open folder**, **Add to hosts…** (opens **Add / revoke** with the key filled
in — you still pick the hosts and type `add`), **Convert / export…**.

**Generate key pair…** makes a new pair with the system's `ssh-keygen`:

| Field | Default |
|---|---|
| Type | **Ed25519** (also ECDSA P-256 / 384 / 521, RSA 2048–8192, default 4096) |
| File | `~/.ssh/id_ed25519` — or `id_ed25519_2`, `_3` … when that name is taken; the name follows the type until you change it |
| Comment | `you@this-computer` |
| Passphrase | empty is allowed, with a warning; type it twice |

An existing file is never overwritten. The passphrase never appears on a command line:
`ssh-keygen` writes the key into a private folder in `~/.ssh`, Telepad encrypts it there,
narrows its permissions there (Windows: your account by its SID, so domain and
Microsoft accounts work too), then moves `id_…` and `id_….pub` into place. If the
permissions cannot be narrowed, the key is still created and the status bar says so. The private key is readable by your user only
(Windows: your account, plus SYSTEM and Administrators as `ssh-keygen` sets them;
macOS / Linux: mode 600, `~/.ssh` 700).
Without `ssh-keygen` (Windows: the *OpenSSH Client* optional feature) the dialog says what
to install.

**Convert / export…** writes the key in another format, as a **new file** you choose (the
source is never changed):

![Convert / export dialog](images/my-keys-convert.png)

In the dialog:

- The key and its type; the passphrase field when it has one.
- **Write as**: the format (here PuTTY PPK v3). Greyed out: this key type has no such form
  (here PEM for an Ed25519 key; hover for the reason).
- Keep the passphrase, set a new one, or none (a warning when the result has none).
- **Save as…** opens the save dialog; the result is shown in green.


```mermaid
flowchart LR
    src["Key file<br/>OpenSSH · PPK · PEM · PKCS#8<br/>PKCS#12 · JWK · DER · OpenPGP"] -->|passphrase if it has one| key(("key in memory"))
    key --> o["OpenSSH"]
    key --> p["PuTTY PPK v3 / v2"]
    key --> pem["PEM PKCS#1 / SEC1"]
    key --> p8["PKCS#8 (encrypted or not)"]
    key --> der["DER"]
    key --> p12["PKCS#12 (.p12 / .pfx)"]
    key --> jwk["JWK"]
    key --> pgp["OpenPGP / GPG"]
    key --> pub["Public only: OpenSSH line,<br/>PEM, DER, JWK"]
```

| Target | Key types | Passphrase |
|---|---|---|
| OpenSSH | all | keep, new or none |
| PuTTY PPK v3 (PuTTY 0.75+, WinSCP 5.20+) / v2 (older) | Ed25519, ECDSA, RSA, DSA | keep, new or none (v3: Argon2id, v2: AES as PuTTY does) |
| PEM | RSA (PKCS#1), ECDSA P-256 / P-384 (SEC1); not Ed25519 | none (written in clear, with a warning) |
| PKCS#8 | Ed25519, RSA, ECDSA P-256 / P-384 | keep, new or none |
| DER | as PKCS#8 | none |
| PKCS#12 | as PKCS#8 (key only, no certificate) | required |
| JWK | Ed25519, RSA, ECDSA P-256 / P-384 | none |
| OpenPGP / GPG (`.asc`) | Ed25519, RSA (a v4 key that signs and certifies, with the **User ID** you type, e.g. `Name <mail@example.com>`) | keep, new or none |
| Public key only | all of the above | — |

A format that cannot hold the selected key is greyed out; hover it for the reason. An
encrypted key asks for its passphrase first; a wrong one says so. Private output files are
readable by your user only; an OpenSSH result gets its `.pub` next to it. **Import…** opens
a key file from anywhere (for example a PuTTY `.ppk` from an old computer) in the same
dialog, with OpenSSH as the target, so `ssh` and Telepad can use it. Telepad's PuTTY files
were checked against PuTTY's own `puttygen` (0.83), both ways.

OpenPGP (GPG) secret keys — armoured `.asc` or binary `.gpg` — are read too (Ed25519
and RSA primary keys), so **Import…** turns them into OpenSSH keys; their User ID
becomes the comment. Telepad's OpenPGP output was checked with GnuPG 2.4.7: it imports
it, exports the same SSH key and signs with it. Old PEM files encrypted with
`Proc-Type: 4,ENCRYPTED` need `ssh-keygen -p -f <file>` once.

## Database browser (MariaDB / MySQL / PostgreSQL)

Telepad opens the databases it already sees, HeidiSQL style, through the SSH login it
already uses: no database port is opened to the network and no tunnel or client has to
be set up by hand.

**Where the button is**

- A running container whose image is MariaDB, MySQL, Percona or PostgreSQL (also
  `bitnami/postgresql`, PostGIS, TimescaleDB): its **☰** menu (host detail → Docker, and
  Overview — Docker) has **Open database…**. Tools such as exporters, phpMyAdmin,
  Adminer and pgAdmin are not offered.
- A database installed on the host itself (`mysqld` / `mariadbd` / `postgres` in the
  listening ports, or port 3306 / 5432 with no visible owner that no container
  publishes): the host detail header shows **Open MariaDB / MySQL :3306** or
  **Open PostgreSQL :5432**.

Each database opens in its own window inside Telepad. Opening the same one again does nothing while
its window is open.

**Connect**

The window starts with the connect dialog (like HeidiSQL's session manager):

- **User**, **Password**, **Database** (optional; PostgreSQL uses `postgres` when empty).
  For a container the user is filled in from its `MARIADB_USER` / `MYSQL_USER` /
  `POSTGRES_USER`; only that name is read (the filtering happens on the host, so
  passwords in the container's environment never leave it).
- **Save password in the system password store**: Windows Credential Manager, macOS
  Keychain, or the Linux Secret Service (GNOME Keyring on Ubuntu and CentOS / RHEL
  desktops, KWallet on KDE). With a saved password, leave the field empty. When no store
  is available (e.g. a Linux desktop without a keyring) the box is disabled and the
  password is asked for each time. Passwords are never written to `telepad.db` or any
  other file.
- **Read-only** (off by default): the server refuses changes from this window, and only
  `SELECT`, `SHOW`, `DESCRIBE`, `EXPLAIN` and `WITH` run in the Query tab. It can be
  switched on and off at any time from the toolbar and is remembered per connection.
- **Connect** opens `ssh -N -L` to the container's address on its Docker network (or to
  the address the host database listens on) and logs in. User, database and the switches
  are remembered. **Forget saved connection** deletes them and the saved password.

If the SSH server does not allow port forwarding (`AllowTcpForwarding no`) or the host
cannot reach the database address, the dialog says so.

**The window**

- Toolbar: **Refresh** (database list and the open database), **Read-only**,
  **Reconnect** (close the connection and log in again, e.g. after the network dropped).
- Left: the tree. MariaDB / MySQL: databases → tables and views. PostgreSQL:
  databases → schemas → tables and views. Click a database or schema to load it, a table
  to open it; right-click for **Open data**, **Structure**, **New table…**,
  **Empty (TRUNCATE)…** and **Drop…**. The box on top filters by name.
- Tabs:
  - **Host**: server version, databases with their size.
  - **Database**: tables of the chosen database / schema with estimated rows, size,
    engine or kind and comment; **New table…**.
  - **Table**: columns (name, type, length / set, unsigned, NULL, default, extra,
    comment), indexes, foreign keys, and for MySQL the CREATE statement.
  - **Data**: the rows (see below).
  - **Query**: SQL (see below).
- The status line at the bottom shows the last error or success.

**Data tab**

- **Filter boxes** above every column title (as in the Senar / wtbapp tables): text =
  contains (any case), `=x` equal, `!x` not equal, `>x` / `<x` greater / less (numbers by
  value), `NULL` empty, `!NULL` has a value; Enter applies. Values are sent as quoted
  literals, never as SQL.
- **Custom WHERE**: the box in the toolbar takes your own SQL condition, e.g.
  `city = 'Springfield'`; it is applied together with the filter boxes. **Filter** (or Enter)
  applies, **Clear filters** removes both.
- **Columns**: search the columns and tick the ones to show; **Show all** / **Hide all**.
  Kept for this table of this connection.
- **Pager** (footer under the grid, it stays visible while the rows scroll): *Record [1 -
  100] of 2 345* (*of many* when the count is not available) on the left; on the right
  **Rows per page** (100 by default; type a number and press Enter, empty = 100, more than
  100 asks first), first / previous, **Page [n] of N** (type a page and press Enter), next /
  last, and the continuous-mode button: in continuous mode scrolling to the bottom adds the
  next page of rows from the server ([Tables](#tables)).
  **↻** reloads. Click a column title (anywhere in it) to sort: ascending, descending, off;
  a new sort or filter goes back to page 1. Click anywhere in a cell to select its row.
- NULL is shown as a grey *NULL*. Long values and binary data are cut (the full length is
  shown); right-click a cell for **Copy value** and **View value…**.
- Editing (only for tables with a primary key or a NOT NULL unique key, and not in
  Read-only): double-click a cell (the value is selected, type to replace it, Enter to
  keep, Esc to cancel), or right-click → **Edit** / **Set NULL**. **Insert row** adds a row
  whose empty cells take the server's default; **Delete row** marks the selected row
  (again to unmark). Changed cells are highlighted.
- Nothing is sent until **Post (n)**: it shows the exact SQL; **Run** saves everything in
  one transaction, and every statement must change exactly one row, otherwise nothing is
  saved and the error is shown (the edits stay so they can be corrected). **Discard** drops
  them. Reload, sort, filter and paging wait until the changes are posted or discarded.
- Tables without such a key, views, binary columns and cut values are shown read-only,
  with the reason above the grid; change them with a query.

**Query tab**

- Several query tabs (**+**, and the close button for the current tab), each with the
  [editor](#editor) of Telepad: SQL colours, line numbers, find and replace, undo. Queries run in
  the database (PostgreSQL: and schema) chosen in the tree.
- **Run** (F9 or Ctrl+Enter) runs the selection, or everything when nothing is selected;
  **Run current statement** (Shift+F9 or Ctrl+Shift+Enter) runs the statement at the
  cursor. Statements run one after the other and stop at the first error, which shows the
  server's message and line. **Cancel** stops a running statement.
- Statements end with `;`. On MySQL / MariaDB a line `DELIMITER <token>` (as in routine
  dumps from HeidiSQL, `mysqldump --routines` or phpMyAdmin) changes the end mark until the
  next `DELIMITER` line, so `CREATE PROCEDURE` / `FUNCTION` / `TRIGGER` / `EVENT` bodies with
  `;` inside run as one statement; `DELIMITER ;` goes back to `;`. The `DELIMITER` lines are
  read by Telepad and never sent to the server. It counts only as the first word of a
  statement, never inside strings, comments or a statement. PostgreSQL has no `DELIMITER`
  (use `$$` bodies).
- `DROP`, `TRUNCATE`, `ALTER … DROP`, and `UPDATE` / `DELETE` without `WHERE` first show
  a confirmation with the statements.
- Each statement's result is a tab: rows (up to 10 000 kept) or rows affected, with the
  time it took.

**Table structure**

- **Edit structure** turns the Table tab into an editor: columns (name, type, length /
  set, unsigned, NULL, default — no default, NULL, text or an SQL expression —,
  auto-increment / identity, collation, comment; add, remove, and for MySQL move up /
  down), indexes (PRIMARY, UNIQUE, KEY, and FULLTEXT for MySQL; pick the columns) and
  foreign keys (columns, referenced schema / table and columns, ON UPDATE / ON DELETE).
- **Save…** shows the generated `ALTER TABLE` statements and runs them only after
  **Run**; **Discard** drops the edits. Index and key columns follow a renamed column.
  PostgreSQL runs all statements in one transaction (a failure changes nothing) and
  cannot reorder columns; MySQL commits each statement on its own.
- **New table…** (Database tab or right-click a database / schema) starts with an
  auto-increment `id` primary key; **Create…** shows the `CREATE TABLE`.
- **Rename…**, **Empty…** (TRUNCATE) and **Drop…** show the statement; Empty and Drop
  also ask you to type the table name.

Closing the window, **Reconnect**, or quitting Telepad stops the SSH tunnel.

### Export and import

- **Export…** (Data tab toolbar): **CSV** (header row, `,` or `;`; cells a spreadsheet would
  read as a formula get a leading `'`, numbers stay as they are), **SQL (INSERT)** (one
  `INSERT` per row with quoted names and values, optionally the `CREATE TABLE` first) or
  **Excel (.xlsx)** (numbers as numbers). CSV and SQL can be **compressed**: **None**,
  **gzip (.gz)** or **zip (.zip)** (one file `<table>.sql` / `<table>.csv` inside); the file
  name follows (`items.sql.gz`), and the result says the size before and after compression. Rows: **Filtered rows (all pages)**, **Whole
  table** or **This page**; the shown columns (tick **Also the hidden columns** for all).
  A save dialog asks for the file; the export runs in the background page by page
  (*exporting… n rows*, **Cancel**), writes `<file>.telepad-part` and renames it when done.
  Values longer than 64 KiB are cut as in the grid; the result says how many.
- **Export result** (Query tab) writes the shown result the same way (each format also as gzip
  or zip).
- **Import…** (not on Read-only connections): pick a CSV / TSV, Excel (`.xlsx`, `.xls`,
  `.ods`; first sheet, first row = column names) or SQL file. CSV and SQL may be gzip or zip
  compressed (`items.sql.gz`, `items.csv.zip`): Telepad looks at the file's first bytes, not
  only its name. A zip with several matching files asks which one. A file that would unpack
  to more than 1 GiB, or that unpacks more than 1000 times its size (a "zip bomb"), is
  refused. The dialog maps each file
  column to a table column by name (change it, or *(skip)*), shows the first rows and the
  first `INSERT` statements with the values. A SQL file is taken only for its `INSERT
  INTO <this table>` statements; anything else is listed and left out. **Import** runs all
  rows in one transaction: the first error undoes everything and names the row.
- Exports and imports are written to the SQL log.

### Export database and Run SQL file

Whole-database dumps and restores, like HeidiSQL's *Export database as SQL* / *Run SQL file*
and `mysqldump` / `psql`. Both are on the window's toolbar (for the database chosen in the
tree; PostgreSQL: the schema) and on a database's (PostgreSQL: schema's) right-click menu.

**Export database…** reads only, so it also works on Read-only connections:

- **Tables**: every base table of the database is ticked; untick the ones to leave out
  (**All** / **None**).
- **Write**: **Structure** (`CREATE TABLE` with indexes and foreign keys), **Data**
  (`INSERT`s), **Views**, **Procedures and functions**, **Triggers** (of the ticked tables)
  and, on MySQL / MariaDB, **Events**.
- **Options**: **DROP … IF EXISTS before each CREATE** (a restore then replaces what exists),
  **CREATE DATABASE and USE first** (PostgreSQL: **CREATE SCHEMA first**), **Keep DEFINER=**
  (off: the file restores for any user), **Rows per INSERT** (1–10000, default 100; an
  `INSERT` is also closed at 1 MiB).
- **Compression**: None (`shop.sql`), gzip (`shop.sql.gz`, the default) or zip
  (`shop.sql.zip`).

A save dialog asks for the file; the export runs in the background with the table, rows and
size on the toolbar and a **Cancel** button (a cancelled export leaves no file). Values are
written whole (not cut at 64 KiB like the grid), binary data as hex, every character as it is.

- MySQL / MariaDB files have no database name in them, so they restore into any database;
  foreign key checks are off while they load, procedures / functions / triggers / events are
  between `DELIMITER ;;` and `DELIMITER ;`, and the `mysql` client, HeidiSQL and **Run SQL
  file** all read them. A trigger's own database name is taken off its head (so it lands where
  the file goes); a routine, trigger or event whose *body* names the database keeps it, and the
  result says which.
- PostgreSQL files keep the schema name (`"sales"."orders"`): sequences, tables with their
  primary / unique / check constraints, data, then indexes, foreign keys and sequence values,
  views, functions and triggers; `INSERT`s, never `COPY`. `psql` and **Run SQL file** read them.
- Objects the login may not read (a routine without the privilege) are left out and named in
  the result.

**Run SQL file…** (never on Read-only connections) restores a `.sql`, `.sql.gz` or `.sql.zip`
into the chosen database. Nothing runs until you have seen the preview:

- the file (packing, size on disk and unpacked), the number of statements and how many of
  each kind (`CREATE TABLE`, `INSERT`, …);
- in red, every statement that drops, empties or changes every row (`DROP`, `TRUNCATE`,
  `DELETE` / `UPDATE` without `WHERE`), with its line;
- lines that switch to or create another database (`USE`, `CREATE / DROP DATABASE`), with
  **Leave out USE / CREATE / DROP DATABASE lines** (on: everything goes into the chosen
  database);
- client commands the server does not take — `psql`'s `\connect`, `\restrict`, …,
  `COPY … FROM stdin` with its data (dump with `pg_dump --inserts`), `mysql`'s `source`, … —
  listed and never sent;
- the first statements.

Then choose **Stop at the first error** or **Go on past errors** (they are listed with
their line); on PostgreSQL **One transaction** (on: an error or Cancel undoes everything).
MySQL / MariaDB commit each `CREATE` / `DROP` / `ALTER` on their own, so what ran before a stop
stays. Type the database name and click **Run n statement(s)**. A progress bar shows the
statements and failures; **Cancel** stops after the statement that runs. The result shows
what ran, the rows, the errors, and the tree is read again. Files are read whole: at most
2 GiB unpacked, UTF-8 text (binary values must be hex, e.g. `mysqldump --hex-blob`). Each run
is one line in the SQL log (kinds, failed statements, never values).

### SQL log

Like HeidiSQL, the bottom of a database window is the **SQL log**: every statement this
connection ran that changed data or structure, also from earlier sessions, newest last.
Its header has **SQL log (_n_)** with a filter, **Log SELECT too** (also log read-only
statements of the Query tab), **Copy all**, **Export…** (CSV) and **Clear…**; each line has
the time (UTC), result, rows, milliseconds, database and a copy button.

| Logged | Shows |
|---|---|
| Grid **Post** | each UPDATE / INSERT / DELETE with its values written in, rows changed, or **rolled back** with the server's error (the whole post is one transaction) |
| Structure changes | the ALTER / CREATE / DROP / TRUNCATE / RENAME you saw before **Run**, done or failed |
| Query tab | each statement that changes something (UPDATE, INSERT, DELETE, ALTER, CREATE, GRANT, …), rows affected, milliseconds, error. SELECT / SHOW / DESCRIBE / EXPLAIN only with **Log SELECT too** |

Every line has the time (UTC), the database / schema and a copy button; **Filter**,
**Copy all**, **Export…** (CSV) and **Clear…** (asks first; this connection only) are at
the top of the panel. Drag its top edge to make it taller. Passwords in `IDENTIFIED BY`,
`PASSWORD '…'` and `PASSWORD('…')` are written as `'***'`; connection passwords are never
logged. The log is kept in `history.db` with the [transfer history](#transfer-history).

## Sensors on each computer

Telepad reads sensors read-only and without administrator rights. What appears depends on
what the computer publishes to a normal user:

| Computer | Sensors shows | Where it comes from |
|---|---|---|
| Linux host or My Computer on Linux | CPU (Intel, AMD), NVMe drives, AMD graphics cards, board fans when the board's sensor driver is loaded (often after `sensors-detect` once) | `/sys/class/hwmon`, `/sys/class/thermal` |
| Linux with an NVIDIA graphics card | the above plus the card's temperature, fan % and power | `nvidia-smi` (the NVIDIA driver publishes nothing in `/sys`) |
| Physical server with a BMC | fans and inlet / exhaust temperatures, after the one-time setup | `ipmitool` (see below) |
| Windows (My Computer) with an NVIDIA graphics card | the card's temperature, fan % and power | `nvidia-smi` (installed with the NVIDIA driver) |
| Windows (My Computer), CPU and board | the ACPI thermal zone, if the board publishes one; many desktop boards do not | Windows (WMI) |
| Windows (My Computer), drives | each NVMe / SATA drive's temperature as *Disk 0*, *Disk 1*, … with its model, **when Windows gives it to a normal user**; many drives and drivers answer only to administrators, and then no row appears | Windows' storage temperature query (the drive is opened without read or write access) |
| Windows (My Computer), AMD graphics | *not read*: AMD's ADLX library is not used, its licence does not allow it in an open-source program; LibreHardwareMonitor's readings appear if it happens to run | — |
| macOS | *not available on macOS* | macOS needs administrator rights for its sensors (its processor, memory, load and uptime are read without them) |
| Virtual machine | usually nothing | VMs have no sensors |

On Windows, CPU and board temperatures and fan speeds are read by the hardware's sensor
chips, which only a kernel driver can reach. Telepad installs no driver and needs no other
program, so when the board publishes no thermal zone, **Sensors** says why: *this PC
publishes no CPU or board temperatures to Windows* (running as administrator would not help),
or *Windows shows this PC's temperatures only to administrators*. If a hardware monitor that
publishes its readings in WMI (LibreHardwareMonitor) happens to run, Telepad also shows those
readings, read-only; a graphics card it reports and `nvidia-smi` also reports is shown once,
and so is a drive that Windows already reported. When only the graphics card and / or the
drives can be read, the note says so (*only the GPU and the drives are readable: …*).

## Graphics: VRAM, load, driver

The **Graphics** section of a host page and of My Computer lists each graphics adapter,
one row per card, with **Name**, **Driver**, **VRAM** (memory on the card), **VRAM used**
(with its share of the VRAM), **GPU load** and **Power** (draw / limit). A cell stays empty
when its source does not report it. Everything is read without administrator rights and
without installing anything:

| Computer | Adapters and VRAM size | VRAM used, GPU load, power |
|---|---|---|
| Windows (My Computer) | every present adapter, integrated ones included, from Windows (WMI); the VRAM size from the display driver's registry key (Windows' own `AdapterRAM` stops at 4 GB) | NVIDIA cards through `nvidia-smi`; *empty for AMD and Intel* (AMD's ADLX library is not used, its licence does not allow it here) |
| Linux host | each card in `/sys/class/drm` with its name from `lspci` (when installed) and AMD's VRAM size | NVIDIA through `nvidia-smi`; AMD (`amdgpu`) from `/sys`: VRAM used and GPU load |
| macOS | each GPU from `system_profiler`; Apple silicon shows *shared with system memory* | — |

Name, driver and VRAM size are read with the daily facts (on My Computer with the slow
facts) and kept in between; VRAM used, load and power are read every round. Server
display chips (ASPEED / Matrox BMC graphics) and virtual machines' display devices are left
out, so a typical server or VM shows no Graphics section. Older NVIDIA drivers that reject
one of the new fields still show the card's temperature, fan and power under **Sensors**.

## Fan speeds and BMC temperatures (IPMI)

CPU temperatures work without setup. Fans and inlet/exhaust temperatures on physical
servers come from the BMC through `ipmitool`, which needs root, so each physical host
needs a one-time setup. Open the host and in **Sensors** click **Set up BMC access…**:
a terminal opens on the host showing the exact commands, waits for Enter and lets
sudo ask for your password. By hand (replace `USER` with the login user):

```bash
sudo apt install ipmitool
echo 'USER ALL=(root) NOPASSWD: /usr/bin/ipmitool sdr type Fan, /usr/bin/ipmitool sdr type Temperature' | sudo tee /etc/sudoers.d/telepad-ipmi
sudo chmod 440 /etc/sudoers.d/telepad-ipmi && sudo visudo -c
```

The rule allows only those two read-only commands. This is the only change Telepad ever
offers to make on a host, and only in a terminal you opened yourself. Virtual machines
have no BMC; the Sensors section says which step is missing on a host that has one.

## Updates

Telepad checks the latest [GitHub release](https://github.com/yohannaftali/telepad/releases)
at start and every 6 hours, in the background, over HTTPS (no account or token). It reads
github.com's normal release pages, not the GitHub API, so an office where many people
share one internet address does not run into GitHub's API limit. If a check fails, it is
tried again after 30 minutes and the reason shows in **Software update…**.

1. When a newer version exists, the top bar shows **Update X available**.
2. Click it (or **☰ → Software update…**) to see the version and a link to the
   release notes.
3. **Update now** checks the release's signature, downloads the zip for your platform, compares it
   with the signed list of checksums and replaces `telepad.exe` and `telepad-check.exe`. If
   anything fails, nothing is replaced.
4. **Restart now** (or **Restart for X** in the top bar) starts the new version.

**Later** hides the button until the next start; **Check now** checks immediately.
Your `telepad.db`, `config` and `.env` are never touched. Under **Update source** you
can turn the checks off or point them at a fork's repository.

If the update is refused, the window says why:

| Message | Meaning |
|---|---|
| `this release is not signed` | The release has no signature (yet). Try again later, or ask the maintainer. |
| `signed with a key this Telepad does not know` | The release comes from somebody else (a fork signs with its own key), or the keys changed since your version: download the new version by hand from the release page. |
| `signature does not match its files` | The files were changed after they were signed. Do not install them; report it as described in `SECURITY.md`. |
| `signed list does not name …` | The signature belongs to another version. |
| `download corrupted` | The download differs from the signed checksum; try again. |

**Install automatically** (under **Update source**, off by default) skips steps 1–3:
when a check finds a newer version, Telepad checks the signature, downloads it and
installs it in the background. Nothing restarts by itself: the top bar shows
**Restart for X**, or the new version starts the next time you open Telepad. **Later**
also pauses automatic installs until the next start.

## Troubleshooting

| Message | What to check |
|---|---|
| `Telepad cannot open its window` (Linux, in the terminal) | Neither OpenGL nor Vulkan was found. Install Mesa (Debian / Ubuntu: `sudo apt install libegl1 libgl1-mesa-dri`); a graphics card is not needed. |
| `authentication failed` | The key is not accepted or the host wants a password. Try `ssh <alias>` in a terminal; check IdentityFile and the server's `authorized_keys`. A key with a passphrase must be loaded in the ssh agent first (macOS: `ssh-add --apple-use-keychain ~/.ssh/id_ed25519`). |
| `private key … is readable by other users` | ssh ignores private keys that others can read (common after copying keys from another computer). Run the `chmod 600 <key>` shown in the message, and `chmod 700 ~/.ssh`. |
| `host key mismatch` | The host's key changed. Verify why, then remove the old line from `~/.ssh/known_hosts`. |
| `connection timed out` + `(no ping reply, SSH port 22 closed)` | The host is down or unreachable from your network (VPN?). It is checked every round and read again as soon as it answers. |
| `connection timed out` + `(no ping reply, SSH port 22 open)` | The machine is up and only drops ping; the SSH timeout was passing (busy host, slow network). It is tried again on the next round. |
| `not reachable: no ping reply, SSH port 22 closed` | The host was down at the last attempt and still is; SSH is skipped until it answers ping or its SSH port opens. |
| `connection timed out` + `(host answers ping …)` | The machine is up but SSH is blocked or not running. |
| `no common SSH algorithm (legacy host)` | Add e.g. `KexAlgorithms +diffie-hellman-group1-sha1` under **Other ssh options**. |
| Sensors: `ipmitool not installed` / `sudo rule missing` | Use **Set up BMC access…** on that host. |
| My Computer Sensors: `this PC publishes no CPU or board temperatures to Windows` / `only the GPU is readable` | Expected on many desktop PCs: the board does not publish its temperatures to Windows, and reading them needs a hardware driver, which Telepad does not install ([Sensors on each computer](#sensors-on-each-computer)). |
| `Another file dialog is still open` | Telepad shows one open / save dialog at a time. Finish or cancel the one that is open (it may be behind another program), then click again. |
| Update check: `cannot reach GitHub` | No internet or a proxy blocks `api.github.com`; Telepad keeps working without updates. |
| `Database from a newer Telepad` / `was upgraded by a newer Telepad` | A newer Telepad upgraded the database schema beyond what this copy supports. Your data is unchanged; click **Update Telepad** on that screen (or download the latest release) and restart. Newer databases with additive changes still open with a status-bar note (`database from a newer Telepad (schema n): some features need an update`) without touching the newer data. |

![The screen of an older Telepad that finds a database from a newer one](images/newer-database.png)

## Command line

```powershell
telepad.exe                              # GUI
telepad.exe --db D:\other\telepad.db     # use another database
telepad.exe --config D:\ssh\config       # import from this config on first start
telepad.exe --prefs D:\other\preference.db  # workspaces from another file
telepad.exe --history D:\other\history.db   # transfer history and SQL log elsewhere
telepad.exe --update-db D:\other\update.db  # Update Strategy and last known info elsewhere
telepad-check.exe                        # check all monitored hosts once, text
telepad-check.exe web01 nas01 --json     # selected hosts, JSON
telepad-check.exe --check-update         # newer release on GitHub?
telepad-check.exe --logins web01         # SSH logins from the host's journal (Log info)
telepad-check.exe --local [--json]       # this computer, as My Computer reads it
telepad-check.exe --export-config C:ackup	elepad.zip [--with-history]  # all settings as a zip
telepad-check.exe --security [--json] [web01 ...]  # security findings (exit 3: an unaccepted Fail)
telepad-check.exe --hunt [--json] all             # search the IOC list on every SSH host (exit 3: hits)
telepad-check.exe --certs [--json] [web01 ...]    # TLS certificates served and kept (exit 3: a Warn / Fail)
```

`telepad-check` exits 0 when every host answered and non-zero otherwise, so it fits in
scripts and scheduled tasks. `--check-update` exits 0 when up to date, 10 when an update
is available and 2 when the check failed.

| Setting | Where |
|---|---|
| Database | `--db <path>`, `TELEPAD_DB`, else `telepad.db` next to `config`, else next to the exe for a portable copy (`portable` file or an existing `telepad.db` there), else the per-user data folder: `%APPDATA%\Telepad`, `~/Library/Application Support/Telepad`, `~/.local/share/telepad` |
| First-run import | `--config <path>`, `TELEPAD_CONFIG`, `./config`, `config` next to the exe, or `config` in the data folder; only read while the database is empty |
| Generated ssh config | `telepad.ssh_config` next to the database (do not edit: rewritten on every change) |
| Workspaces | `--prefs <path>`, `TELEPAD_PREFS`, else `preference.db` next to the database |
| Transfer history and SQL log | `--history <path>`, `TELEPAD_HISTORY`, else `history.db` next to the database (90 days, 50 000 lines) |
| Update Strategy and last known info | `--update-db <path>`, `TELEPAD_UPDATE_DB`, else `update.db` next to the database |
| Fallback key for hosts without IdentityFile | `SSH_IDENTITY_FILE=` in a `.env` file next to `config` |
| ssh binary | `TELEPAD_SSH` (default: Windows `System32\OpenSSH\ssh.exe`, else `ssh` on `PATH`) |

Security model: see [SECURITY.md](../SECURITY.md).
