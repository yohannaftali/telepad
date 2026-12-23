//! Database browser windows (#52–#54): one [`DbSession`] per open window,
//! its messages ([`DbMsg`]), the work it asks for ([`DbEffect`]) and the pure
//! update logic. Writes happen only after the user confirmed the exact SQL.

mod connect;
mod data;
mod io;
mod query;
mod structure;
mod tree;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use telepad_domain::config::HostEntry;
use telepad_domain::db::ddl::{self, TableEdit};
use telepad_domain::db::{
    Cell, DatabaseInfo, DbTarget, Engine, Grid, Login, Profile, ResultSet, ServerInfo, Statement,
    TableInfo, TableKind, TableRef, TableSummary, detect, sql,
};
use telepad_domain::history::{Entry as LogEntry, Kind as LogKind, Outcome};
use telepad_domain::model::HostReport;
use telepad_domain::secret::Secret;

pub type DbId = u64;

/// Rows per Data page offered in the toolbar.
pub const PAGE_SIZES: [u64; 4] = [100, 500, 1000, 5000];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DbTab {
    #[default]
    Host,
    Database,
    Table,
    Data,
    Query,
}

impl DbTab {
    pub const ALL: [DbTab; 5] = [
        DbTab::Host,
        DbTab::Database,
        DbTab::Table,
        DbTab::Data,
        DbTab::Query,
    ];
    pub fn title(self) -> &'static str {
        match self {
            DbTab::Host => "Host",
            DbTab::Database => "Database",
            DbTab::Table => "Table",
            DbTab::Data => "Data",
            DbTab::Query => "Query",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DbStatus {
    /// Connect dialog.
    #[default]
    Login,
    Connecting,
    Ready,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SchemaNode {
    /// Empty for MySQL (a MySQL database has no schemas).
    pub name: String,
    pub tables: Option<Vec<TableSummary>>,
    pub loading: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DbNode {
    pub info: DatabaseInfo,
    /// `None` until opened; MySQL gets one unnamed schema.
    pub schemas: Option<Vec<SchemaNode>>,
    pub loading: bool,
}

/// A row of the Data grid: one that is in the database, or a new one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RowRef {
    Existing(usize),
    New(usize),
}

/// Grid changes not sent yet (HeidiSQL style: they wait for Post).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Edits {
    /// (row, column) -> new value (`None` = NULL).
    pub changed: BTreeMap<(usize, usize), Option<String>>,
    /// New rows: per column `None` = leave out (server default), `Some(v)` = value.
    pub inserted: Vec<Vec<Option<Option<String>>>>,
    pub deleted: BTreeSet<usize>,
}

impl Edits {
    pub fn is_empty(&self) -> bool {
        self.changed.is_empty() && self.inserted.is_empty() && self.deleted.is_empty()
    }
    /// Rows touched.
    pub fn count(&self) -> usize {
        let changed: BTreeSet<usize> = self.changed.keys().map(|(r, _)| *r).collect();
        changed.union(&self.deleted).count() + self.inserted.len()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataView {
    pub table: Option<TableRef>,
    pub grid: Option<Grid>,
    pub offset: u64,
    pub limit: u64,
    pub sort: sql::Sort,
    /// The applied custom WHERE filter (the text box is a draft).
    pub filter: String,
    /// The applied filter boxes under the headers (#138).
    pub cols: Vec<sql::ColFilter>,
    /// Rows matching the filters, when the count worked (#138).
    pub total: Option<u64>,
    /// Columns hidden with the column chooser (#138), kept per table.
    pub hidden: BTreeSet<String>,
    pub loading: bool,
    pub error: Option<String>,
    pub edits: Edits,
    /// Continuous mode (#152): the offset of the rows being added to the
    /// grid, one request at a time.
    pub appending: Option<u64>,
    /// The last page came back short: no more rows to add.
    pub exhausted: bool,
}

/// Rows per Data page of a new table (#138, as in the wtbapp tables).
pub const DATA_PAGE: u64 = 100;

impl Default for DataView {
    fn default() -> Self {
        Self {
            table: None,
            grid: None,
            offset: 0,
            limit: DATA_PAGE,
            sort: None,
            filter: String::new(),
            cols: Vec::new(),
            total: None,
            hidden: BTreeSet::new(),
            loading: false,
            error: None,
            edits: Edits::default(),
            appending: None,
            exhausted: false,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QueryView {
    pub results: Vec<ResultSet>,
    pub running: bool,
    /// Result tab shown.
    pub shown: usize,
}

/// What to reload after a structure change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AfterDdl {
    /// Structure saved: reload its structure, data and the table list.
    ReloadTable(TableRef),
    /// Created or renamed: reload the list and open this table.
    OpenTable(TableRef),
    /// Dropped: reload the list of this database / schema.
    ReloadTables { database: String, schema: String },
}

/// A confirmation the window shows before anything changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DbConfirm {
    /// Query tab statements that need a second look.
    Query {
        tab: usize,
        statements: Vec<String>,
        reasons: Vec<String>,
    },
    /// Grid changes (Post).
    Post { statements: Vec<Statement> },
    /// Structure change; `type_name` must be typed first (TRUNCATE / DROP).
    Ddl {
        title: String,
        database: String,
        statements: Vec<String>,
        type_name: Option<String>,
        after: AfterDdl,
    },
}

#[derive(Debug, Clone, Default)]
pub struct DbSession {
    pub id: DbId,
    pub target: DbTarget,
    pub status: DbStatus,
    /// Last error (connect, load, run, save), shown in the window.
    pub error: Option<String>,
    /// Last success message, shown in the window's status line.
    pub notice: Option<String>,
    /// The OS password store can be used (else why not).
    pub store: Option<Result<(), String>>,
    /// A password is saved for this connection.
    pub saved_password: bool,
    pub version: String,
    pub read_only: bool,
    pub databases: Vec<DbNode>,
    /// Database and schema of the Database tab and of the Query tab.
    pub current: Option<(String, String)>,
    pub info: Option<TableInfo>,
    pub tab: DbTab,
    pub data: DataView,
    pub queries: Vec<QueryView>,
    pub query_tab: usize,
    pub confirm: Option<DbConfirm>,
    /// A structure change is running.
    pub ddl_running: bool,
    /// Reopened from a workspace (#99): database / schema to go back to.
    pub restore: Option<(String, String)>,
    /// Reopened from a workspace: connect once the profile is loaded, when a
    /// password is saved (else the connect form waits for the user).
    pub auto_connect: bool,
    /// SQL log (#100): this connection's history, oldest first (earlier
    /// sessions from `history.db`, then what ran now).
    pub log: Vec<telepad_domain::history::Entry>,
    /// Statements sent and not answered yet, logged when they are.
    pub running_log: Option<RunningLog>,
    /// An export running (#139): rows written so far.
    pub exporting: Option<u64>,
    /// The Import dialog (#139): the file read, waiting for Import.
    pub import: Option<ImportView>,
    /// Export database running (#244): where it is.
    pub dumping: Option<telepad_domain::db::dump::DumpProgress>,
    /// Run SQL file (#244): the file read, its preview, the run.
    pub run_file: Option<crate::db_dump::RunFileView>,
    /// A zip with several files: which one (#244).
    pub zip_choice: Option<crate::db_dump::ZipChoice>,
}

/// The Export dialog (#139).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExportForm {
    pub format: telepad_domain::db::io::Format,
    pub scope: telepad_domain::db::io::Scope,
    pub semicolon: bool,
    /// SQL: CREATE TABLE first.
    pub create: bool,
    /// Also the hidden columns.
    pub all_columns: bool,
    /// CSV / SQL: gzip or zip (#244).
    pub compression: telepad_domain::db::compress::Compression,
}

/// A file read for import (#139).
#[derive(Debug, Clone, PartialEq)]
pub struct ImportView {
    pub name: String,
    pub file: telepad_domain::db::io::ImportFile,
    pub running: bool,
}

/// What a running Post / structure change sent, for the SQL log (#100).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningLog {
    pub title: String,
    pub statements: Vec<String>,
    pub database: String,
}

impl DbSession {
    pub fn engine(&self) -> Engine {
        self.target.engine
    }

    /// Database and schema a workspace reopens it at (#99).
    pub fn restore_point(&self) -> (String, String) {
        self.current
            .clone()
            .or_else(|| self.restore.clone())
            .unwrap_or_default()
    }

    pub fn node(&self, database: &str) -> Option<&DbNode> {
        self.databases.iter().find(|n| n.info.name == database)
    }

    fn node_mut(&mut self, database: &str) -> Option<&mut DbNode> {
        self.databases.iter_mut().find(|n| n.info.name == database)
    }

    fn schema_mut(&mut self, database: &str, schema: &str) -> Option<&mut SchemaNode> {
        self.node_mut(database)?
            .schemas
            .as_mut()?
            .iter_mut()
            .find(|s| s.name == schema)
    }

    /// Tables of the current database / schema, if loaded.
    pub fn current_tables(&self) -> Option<&Vec<TableSummary>> {
        let (db, schema) = self.current.as_ref()?;
        self.node(db)?
            .schemas
            .as_ref()?
            .iter()
            .find(|s| &s.name == schema)?
            .tables
            .as_ref()
    }

    pub fn summary(&self, t: &TableRef) -> Option<&TableSummary> {
        self.node(&t.database)?
            .schemas
            .as_ref()?
            .iter()
            .find(|s| s.name == t.schema)?
            .tables
            .as_ref()?
            .iter()
            .find(|x| x.name == t.table)
    }

    /// Why rows of the open table cannot be edited, or `None` when they can.
    pub fn edit_blocked(&self) -> Option<String> {
        if self.read_only {
            return Some("Read-only is on".into());
        }
        let info = self.info.as_ref()?;
        if info.kind == TableKind::View {
            return Some("Views are shown read-only".into());
        }
        if info.row_key().is_none() {
            return Some(
                "No primary key or NOT NULL unique key: rows cannot be identified, so they are shown read-only (change them with a query)".into(),
            );
        }
        None
    }

    /// Column `col` of the grid can be edited.
    pub fn column_editable(&self, col: usize) -> bool {
        let (Some(info), Some(grid)) = (&self.info, &self.data.grid) else {
            return false;
        };
        grid.columns
            .get(col)
            .and_then(|n| info.column(n))
            .is_some_and(|c| c.grid_editable())
    }

    /// The value shown for a cell, with pending edits applied.
    pub fn cell_value(&self, row: RowRef, col: usize) -> Option<Cell> {
        match row {
            RowRef::Existing(r) => {
                if let Some(v) = self.data.edits.changed.get(&(r, col)) {
                    return Some(v.as_ref().map_or(Cell::Null, |s| Cell::Text(s.clone())));
                }
                self.data.grid.as_ref()?.rows.get(r)?.get(col).cloned()
            }
            RowRef::New(i) => self
                .data
                .edits
                .inserted
                .get(i)?
                .get(col)?
                .as_ref()
                .map(|v| v.as_ref().map_or(Cell::Null, |s| Cell::Text(s.clone()))),
        }
    }
}

/// Connect dialog fields and other text the database window binds to.
#[derive(Clone, Default)]
pub struct DbDraft {
    pub user: String,
    pub password: Secret,
    pub database: String,
    pub save_password: bool,
    pub tree_filter: String,
    pub data_filter: String,
    /// One text per query tab.
    pub queries: Vec<String>,
    /// Cell being edited: row, column, text, NULL.
    pub cell: Option<(RowRef, usize, String, bool)>,
    pub selected_row: Option<RowRef>,
    /// Text typed into a TRUNCATE / DROP confirmation.
    pub typed: String,
    /// Structure editor of the open table.
    pub structure: Option<TableEdit>,
    /// New table: database, schema, name and its columns.
    pub new_table: Option<NewTable>,
    /// Rename the open table to this name.
    pub rename: Option<String>,
    /// Full value shown in the viewer: title and text.
    pub viewer: Option<(String, String)>,
    /// SQL log panel (#100): filter text, also log SELECT / SHOW …,
    /// Clear waiting for its confirmation.
    pub log_filter: String,
    pub log_select: bool,
    pub log_clear: bool,
    /// Data grid (#138): the filter box of each column (by name), the pager
    /// footer, and the column chooser's search text.
    pub col_filters: BTreeMap<String, String>,
    pub pager: crate::pager::Pager,
    pub column_search: String,
    /// Export / import (#139): the open Export form, the import column map
    /// (file column → table column, `None` = not imported).
    pub export: Option<ExportForm>,
    pub import_map: Vec<Option<String>>,
    /// Export database form (#244).
    pub dump: Option<crate::db_dump::DumpForm>,
    /// Run SQL file (#244): the database name typed to confirm, and how.
    pub run_typed: String,
    pub run_opts: telepad_domain::db::restore::RunOpts,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewTable {
    pub database: String,
    pub schema: String,
    pub name: String,
    pub edit: TableEdit,
}

impl fmt::Debug for DbDraft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DbDraft")
            .field("user", &self.user)
            .field("password", &self.password)
            .field("database", &self.database)
            .field("save_password", &self.save_password)
            .finish_non_exhaustive()
    }
}

/// Work for a session's worker (one at a time, in order).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DbJob {
    Databases,
    Schemas {
        database: String,
    },
    Tables {
        database: String,
        schema: String,
    },
    Info(TableRef),
    Page {
        table: TableRef,
        filter: String,
        cols: Vec<sql::ColFilter>,
        sort: sql::Sort,
        offset: u64,
        limit: u64,
    },
    Run {
        tab: usize,
        database: String,
        schema: String,
        statements: Vec<String>,
    },
    /// Write rows to a file page by page (#139) → [`DbMsg::ExportProgress`]
    /// …, [`DbMsg::Exported`]. `page`: only this (offset, limit).
    Export {
        table: TableRef,
        filter: String,
        cols: Vec<sql::ColFilter>,
        sort: sql::Sort,
        page: Option<(u64, u64)>,
        spec: telepad_domain::db::io::ExportSpec,
        path: std::path::PathBuf,
    },
    /// Whole-database dump into `path` (#244) → [`DbMsg::DumpProgress`]
    /// …, [`DbMsg::Dumped`].
    Dump {
        spec: telepad_domain::db::dump::DumpSpec,
        path: std::path::PathBuf,
    },
    /// Run SQL file (#244) → [`DbMsg::RunFileProgress`] …,
    /// [`DbMsg::RunFileDone`].
    RunFile {
        database: String,
        schema: String,
        text: crate::db_dump::SqlText,
        plan: std::sync::Arc<telepad_domain::db::restore::Plan>,
        opts: telepad_domain::db::restore::RunOpts,
    },
    /// Rows of a file in one transaction (#139) → [`DbMsg::Imported`].
    Import {
        database: String,
        statements: Vec<Statement>,
    },
    Apply {
        database: String,
        statements: Vec<Statement>,
    },
    Ddl {
        database: String,
        statements: Vec<String>,
        after: AfterDdl,
    },
    ReadOnly(bool),
}

#[derive(Debug, Clone)]
pub enum DbEffect {
    /// Saved connection, password store, saved password → [`DbMsg::Loaded`];
    /// for a container also its user name → [`DbMsg::EnvUser`].
    LoadProfile {
        id: DbId,
        target: DbTarget,
        host: HostEntry,
    },
    /// Tunnel + login → [`DbMsg::Connected`]. An empty password with
    /// `use_saved_password` reads the saved one. On success the profile is
    /// saved, and the password saved or forgotten as the profile says.
    Connect {
        id: DbId,
        target: DbTarget,
        host: HostEntry,
        login: Login,
        use_saved_password: bool,
        profile: Profile,
    },
    Job {
        id: DbId,
        job: DbJob,
    },
    /// Save dialog, then [`DbJob::Export`] / [`DbJob::Dump`] on the worker
    /// (#139, #244); nothing when the dialog is cancelled.
    Export {
        id: DbId,
        name: String,
        job: DbJob,
    },
    /// Save dialog, then write rows already loaded (a query result, #139)
    /// → [`DbMsg::Exported`].
    ExportRows {
        id: DbId,
        name: String,
        engine: Engine,
        grid: Grid,
        spec: telepad_domain::db::io::ExportSpec,
    },
    /// Open dialog and read the file (#139) → [`DbMsg::ImportLoaded`], or
    /// [`DbMsg::ZipChoose`] for a zip with several files. `path` / `entry`:
    /// no dialog, this file (and zip entry, #244).
    PickImport {
        id: DbId,
        engine: Engine,
        table: TableRef,
        path: Option<std::path::PathBuf>,
        entry: Option<String>,
    },
    /// Open dialog, read and plan a SQL file without running it (#244) →
    /// [`DbMsg::RunFileLoaded`] or [`DbMsg::ZipChoose`].
    PickRunFile {
        id: DbId,
        engine: Engine,
        database: String,
        schema: String,
        path: Option<std::path::PathBuf>,
        entry: Option<String>,
    },
    /// Hidden columns saved for this table (#138) → [`DbMsg::HiddenLoaded`].
    LoadHidden {
        id: DbId,
        key: String,
        table: TableRef,
    },
    /// Keep the hidden columns of a table (`settings`, per connection).
    SaveHidden {
        key: String,
        hidden: BTreeSet<String>,
    },
    /// Stop the running statement.
    Cancel(DbId),
    /// Close the connection and its tunnel.
    Close(DbId),
    SaveProfile(Profile),
    /// Delete the saved connection and password → [`DbMsg::Forgotten`].
    Forget {
        id: DbId,
        key: String,
    },
    /// Write one SQL log entry to `history.db` (#100).
    Log(telepad_domain::history::Entry),
    /// This connection's history → [`DbMsg::LogLoaded`].
    LoadLog {
        id: DbId,
        key: String,
    },
    ClearLog {
        key: String,
    },
    /// Save the entries as CSV (native save dialog).
    ExportLog(Vec<telepad_domain::history::Entry>),
}

#[derive(Debug, Clone)]
pub enum DbMsg {
    Open(DbTarget),
    /// Reopen from a workspace (#99): open, connect with the saved password
    /// if there is one, go back to this database / schema.
    Restore {
        target: DbTarget,
        database: String,
        schema: String,
    },
    Loaded {
        id: DbId,
        profile: Option<Profile>,
        store: Result<(), String>,
        saved_password: bool,
    },
    EnvUser {
        id: DbId,
        user: Option<String>,
    },
    Connect(DbId),
    Connected {
        id: DbId,
        result: Result<ServerInfo, String>,
    },
    Close(DbId),
    /// Drop the (lost) connection and show the connect dialog again.
    Reconnect(DbId),
    Forget(DbId),
    Forgotten {
        id: DbId,
        result: Result<(), String>,
    },
    SetReadOnly(DbId, bool),
    ReadOnlySet {
        id: DbId,
        on: bool,
        result: Result<(), String>,
    },
    Refresh(DbId),
    DatabasesLoaded {
        id: DbId,
        result: Result<Vec<DatabaseInfo>, String>,
    },
    SelectDatabase {
        id: DbId,
        database: String,
    },
    SchemasLoaded {
        id: DbId,
        database: String,
        result: Result<Vec<String>, String>,
    },
    SelectSchema {
        id: DbId,
        database: String,
        schema: String,
    },
    TablesLoaded {
        id: DbId,
        database: String,
        schema: String,
        result: Result<Vec<TableSummary>, String>,
    },
    SelectTable {
        id: DbId,
        table: TableRef,
    },
    InfoLoaded {
        id: DbId,
        table: TableRef,
        result: Result<TableInfo, String>,
    },
    Tab(DbId, DbTab),
    DataReload(DbId),
    DataApplyFilter(DbId),
    DataSort {
        id: DbId,
        column: String,
    },
    DataPage {
        id: DbId,
        forward: bool,
    },
    DataLimit {
        id: DbId,
        limit: u64,
    },
    PageLoaded {
        id: DbId,
        table: TableRef,
        offset: u64,
        result: Result<Grid, String>,
        /// Rows matching the filters (`None`: the count failed).
        total: Option<u64>,
    },
    /// The pager footer changed (page or rows per page, from the draft; #138).
    DataGo(DbId),
    /// Continuous mode (#152): the grid was scrolled to its bottom; add the
    /// next rows from the server.
    DataMore(DbId),
    /// The column chooser (#138): these columns are hidden.
    SetHidden {
        id: DbId,
        hidden: BTreeSet<String>,
    },
    /// The hidden columns saved for a table.
    HiddenLoaded {
        id: DbId,
        table: TableRef,
        hidden: BTreeSet<String>,
    },
    /// Export / import of table data (#139).
    ExportOpen(DbId),
    ExportClose(DbId),
    /// Run the Export form (a save dialog comes first).
    ExportRun(DbId),
    ExportProgress {
        id: DbId,
        rows: u64,
    },
    Exported {
        id: DbId,
        result: Result<telepad_domain::db::io::ExportDone, telepad_domain::db::JobError>,
    },
    /// Export the shown result of the Query tab (#139).
    ExportResult {
        id: DbId,
        format: telepad_domain::db::io::Format,
        compression: telepad_domain::db::compress::Compression,
    },
    /// Export database… on a database (PostgreSQL: schema) of the tree (#244).
    DumpOpen {
        id: DbId,
        database: String,
        schema: String,
    },
    DumpClose(DbId),
    /// Run the Export database form (a save dialog comes first).
    DumpRun(DbId),
    DumpProgress {
        id: DbId,
        progress: telepad_domain::db::dump::DumpProgress,
    },
    Dumped {
        id: DbId,
        database: String,
        result: Result<telepad_domain::db::dump::DumpDone, telepad_domain::db::JobError>,
    },
    /// Run SQL file… into a database (PostgreSQL: schema) (#244).
    RunFileOpen {
        id: DbId,
        database: String,
        schema: String,
    },
    RunFileLoaded {
        id: DbId,
        database: String,
        schema: String,
        result: Result<crate::db_dump::SqlFile, String>,
    },
    /// Run it (the database name must be typed).
    RunFileRun(DbId),
    RunFileProgress {
        id: DbId,
        progress: telepad_domain::db::restore::RunProgress,
    },
    RunFileDone {
        id: DbId,
        result: Result<telepad_domain::db::restore::RunDone, String>,
    },
    RunFileClose(DbId),
    /// A zip holds several files (#244): ask which.
    ZipChoose {
        id: DbId,
        purpose: crate::db_dump::ZipFor,
        path: std::path::PathBuf,
        entries: Vec<String>,
    },
    /// The entry picked (`None`: Cancel).
    ZipPick {
        id: DbId,
        entry: Option<String>,
    },
    /// Pick a file to import (open dialog), then read it.
    ImportOpen(DbId),
    ImportLoaded {
        id: DbId,
        result: Result<(String, telepad_domain::db::io::ImportFile), String>,
    },
    ImportClose(DbId),
    /// Import the file with the map (one transaction).
    ImportRun(DbId),
    Imported {
        id: DbId,
        result: Result<u64, String>,
    },
    /// Cell edited (`None` = NULL).
    SetCell {
        id: DbId,
        row: RowRef,
        col: usize,
        value: Option<String>,
    },
    InsertRow(DbId),
    /// Mark an existing row for deletion (again: unmark), or drop a new row.
    DeleteRow {
        id: DbId,
        row: RowRef,
    },
    Discard(DbId),
    /// Show the SQL of the pending grid changes.
    Post(DbId),
    Posted {
        id: DbId,
        result: Result<u64, String>,
    },
    QueryNew(DbId),
    QueryClose {
        id: DbId,
        tab: usize,
    },
    QuerySelect {
        id: DbId,
        tab: usize,
    },
    QueryResultTab {
        id: DbId,
        shown: usize,
    },
    /// Run this text (all or the selection), split into statements.
    QueryRun {
        id: DbId,
        text: String,
    },
    /// Run the statement at the cursor as it is (not split again: its
    /// `DELIMITER` context is gone, #243).
    QueryRunOne {
        id: DbId,
        text: String,
    },
    QueryDone {
        id: DbId,
        tab: usize,
        results: Vec<ResultSet>,
    },
    Cancel(DbId),
    ConfirmOk(DbId),
    ConfirmCancel(DbId),
    StructureEdit(DbId),
    StructureDiscard(DbId),
    StructureSave(DbId),
    NewTable {
        id: DbId,
        database: String,
        schema: String,
    },
    NewTableCancel(DbId),
    NewTableSave(DbId),
    RenameTable(DbId),
    RenameCancel(DbId),
    RenameSave(DbId),
    TruncateTable {
        id: DbId,
        table: TableRef,
    },
    DropTable {
        id: DbId,
        table: TableRef,
    },
    DdlDone {
        id: DbId,
        result: Result<(), String>,
        after: AfterDdl,
    },
    LogLoaded {
        id: DbId,
        result: Result<Vec<telepad_domain::history::Entry>, String>,
    },
    /// Clear the SQL log of this connection (asked first in the window).
    LogClear(DbId),
    /// Export the shown (filtered) SQL log.
    LogExport(DbId),
}

/// Databases on a host: in its running containers, then installed on it.
pub fn host_db_targets(alias: &str, report: &HostReport) -> Vec<DbTarget> {
    let mut v: Vec<DbTarget> = report
        .docker
        .containers
        .iter()
        .filter_map(|c| detect::container_target(alias, c))
        .collect();
    v.extend(detect::host_targets(alias, report));
    v
}

pub(crate) fn job(fx: &mut Vec<DbEffect>, id: DbId, job: DbJob) {
    fx.push(DbEffect::Job { id, job });
}

/// The statements an import runs (#139): a SQL file's INSERTs as they are,
/// else one bound INSERT per row with the mapped columns.
pub fn import_statements(
    engine: Engine,
    t: &TableRef,
    info: &TableInfo,
    v: &ImportView,
    map: &[Option<String>],
) -> Vec<Statement> {
    use telepad_domain::db::io::Format;
    if v.file.format == Format::Sql {
        return v
            .file
            .statements
            .iter()
            .map(|s| Statement {
                sql: s.clone(),
                params: vec![],
            })
            .collect();
    }
    if map.iter().all(Option::is_none) {
        return Vec::new();
    }
    telepad_domain::db::io::import_statements(engine, t, &info.columns, map, &v.file.rows)
}

/// The pager of the shown page (back to the model after a refused change);
/// the mode stays as it was (#152).
fn pager_of(v: &DataView, was: &crate::pager::Pager) -> crate::pager::Pager {
    let per = v.limit.max(1);
    let mut p = crate::pager::Pager::new(per as usize);
    p.page = (v.offset / per) as usize;
    p.page_text = (p.page + 1).to_string();
    p.continuous = was.continuous;
    p.mode_set = was.mode_set;
    p.loaded = v.grid.as_ref().map_or(per as usize, |g| g.rows.len());
    p
}

/// Settings key of a table's hidden columns, per saved connection (#138).
pub fn hidden_key(target: &DbTarget, t: &TableRef) -> String {
    format!(
        "db_hidden:{}:{}.{}.{}",
        target.key(),
        t.database,
        t.schema,
        t.table
    )
}

fn page_job(s: &DbSession) -> Option<DbJob> {
    Some(DbJob::Page {
        table: s.data.table.clone()?,
        filter: s.data.filter.clone(),
        cols: s.data.cols.clone(),
        sort: s.data.sort.clone(),
        offset: s.data.offset,
        limit: s.data.limit,
    })
}

fn reload_page(s: &mut DbSession, fx: &mut Vec<DbEffect>) {
    if let Some(j) = page_job(s) {
        s.data.loading = true;
        s.data.error = None;
        s.data.appending = None;
        s.data.exhausted = false;
        job(fx, s.id, j);
    }
}

/// Grid changes as statements: updates, inserts, then deletes.
pub fn post_statements(s: &DbSession) -> Result<Vec<Statement>, String> {
    if let Some(why) = s.edit_blocked() {
        return Err(why);
    }
    let info = s
        .info
        .as_ref()
        .ok_or("The table structure is still loading")?;
    let key = info.row_key().ok_or("No key to identify rows")?;
    let grid = s.data.grid.as_ref().ok_or("No rows loaded")?;
    let engine = s.engine();
    let t = &info.table;
    let name = |i: usize| grid.columns.get(i).cloned().unwrap_or_default();
    let key_of = |r: usize| -> Result<Vec<(String, Option<String>)>, String> {
        key.iter()
            .map(|k| {
                let i = grid
                    .columns
                    .iter()
                    .position(|c| c == k)
                    .ok_or_else(|| format!("Key column {k} is not in the grid"))?;
                let cell = grid
                    .rows
                    .get(r)
                    .and_then(|row| row.get(i))
                    .ok_or("Row is gone; reload")?;
                if !cell.editable() {
                    return Err(format!(
                        "Row {}: the key value is too long or binary to identify the row",
                        r + 1
                    ));
                }
                Ok((k.clone(), cell.as_value().map(str::to_string)))
            })
            .collect()
    };
    let e = &s.data.edits;
    let mut out = Vec::new();
    let rows: BTreeSet<usize> = e.changed.keys().map(|(r, _)| *r).collect();
    for r in rows.iter().filter(|r| !e.deleted.contains(r)) {
        let set: Vec<(String, Option<String>)> = e
            .changed
            .range((*r, 0)..=(*r, usize::MAX))
            .map(|((_, c), v)| (name(*c), v.clone()))
            .collect();
        out.push(sql::update_row(
            engine,
            t,
            &info.columns,
            &key_of(*r)?,
            &set,
        ));
    }
    for row in &e.inserted {
        let values: Vec<(String, Option<String>)> = row
            .iter()
            .enumerate()
            .filter_map(|(c, v)| v.clone().map(|v| (name(c), v)))
            .collect();
        out.push(sql::insert_row(engine, t, &info.columns, &values));
    }
    for r in &e.deleted {
        out.push(sql::delete_row(engine, t, &info.columns, &key_of(*r)?));
    }
    Ok(out)
}

fn ask_ddl(
    s: &mut DbSession,
    title: &str,
    database: &str,
    statements: Result<Vec<String>, String>,
    type_name: Option<String>,
    after: AfterDdl,
) {
    if s.read_only {
        s.error = Some("Read-only is on: switch it off to change the structure".into());
        return;
    }
    match statements {
        Ok(v) if v.is_empty() => s.notice = Some("Nothing changed".into()),
        Ok(statements) => {
            s.error = None;
            s.confirm = Some(DbConfirm::Ddl {
                title: title.into(),
                database: database.into(),
                statements,
                type_name,
                after,
            });
        }
        Err(e) => s.error = Some(e),
    }
}

/// Apply one database-window message. `hosts` resolves the host entry of a
/// target; `drafts` are the windows' form fields.
pub fn update(
    sessions: &mut Vec<DbSession>,
    drafts: &mut BTreeMap<DbId, DbDraft>,
    next_id: &mut DbId,
    host_entry: &dyn Fn(&str) -> Option<HostEntry>,
    msg: DbMsg,
) -> Vec<DbEffect> {
    let mut fx = Vec::new();
    if let DbMsg::Restore {
        target,
        database,
        schema,
    } = msg
    {
        let key = target.key();
        if sessions.iter().any(|s| s.target.key() == key) {
            return fx;
        }
        fx = update(sessions, drafts, next_id, host_entry, DbMsg::Open(target));
        if let Some(s) = sessions.iter_mut().find(|s| s.target.key() == key) {
            s.restore = Some((database, schema));
            s.auto_connect = true;
        }
        return fx;
    }
    if let DbMsg::Open(target) = msg {
        if sessions.iter().any(|s| s.target.key() == target.key()) {
            return fx;
        }
        let Some(host) = host_entry(&target.host) else {
            return fx;
        };
        *next_id += 1;
        let id = *next_id;
        let engine = target.engine;
        sessions.push(DbSession {
            id,
            target: target.clone(),
            queries: vec![QueryView::default()],
            ..Default::default()
        });
        drafts.insert(
            id,
            DbDraft {
                user: engine.default_user().into(),
                queries: vec![String::new()],
                ..Default::default()
            },
        );
        fx.push(DbEffect::LoadLog {
            id,
            key: target.key(),
        });
        fx.push(DbEffect::LoadProfile { id, target, host });
        return fx;
    }
    let id = msg_id(&msg);
    let Some(pos) = sessions.iter().position(|s| s.id == id) else {
        return fx;
    };
    if let DbMsg::Close(_) = msg {
        sessions.remove(pos);
        drafts.remove(&id);
        fx.push(DbEffect::Close(id));
        return fx;
    }
    let mut reopen: Option<(TableRef, DbTab)> = None;
    let mut connect_now = false;
    let s = &mut sessions[pos];
    let d = drafts.entry(id).or_default();
    match msg {
        DbMsg::Open(_) | DbMsg::Restore { .. } | DbMsg::Close(_) => {}
        msg @ (DbMsg::LogLoaded { .. }
        | DbMsg::LogClear(..)
        | DbMsg::LogExport(..)
        | DbMsg::Loaded { .. }
        | DbMsg::EnvUser { .. }
        | DbMsg::Connect(..)
        | DbMsg::Connected { .. }
        | DbMsg::Reconnect(..)
        | DbMsg::Forget(..)
        | DbMsg::Forgotten { .. }
        | DbMsg::SetReadOnly(..)
        | DbMsg::ReadOnlySet { .. }) => {
            connect::connect(s, d, host_entry, &mut connect_now, &mut fx, msg)
        }
        msg @ (DbMsg::Refresh(..)
        | DbMsg::DatabasesLoaded { .. }
        | DbMsg::SelectDatabase { .. }
        | DbMsg::SchemasLoaded { .. }
        | DbMsg::SelectSchema { .. }
        | DbMsg::TablesLoaded { .. }
        | DbMsg::SelectTable { .. }
        | DbMsg::InfoLoaded { .. }
        | DbMsg::Tab(..)) => tree::tree(s, d, &mut fx, msg),
        msg @ (DbMsg::DataReload(..)
        | DbMsg::DataApplyFilter(..)
        | DbMsg::DataSort { .. }
        | DbMsg::DataPage { .. }
        | DbMsg::DataLimit { .. }
        | DbMsg::DataGo(..)
        | DbMsg::DataMore(..)
        | DbMsg::SetHidden { .. }
        | DbMsg::HiddenLoaded { .. }
        | DbMsg::PageLoaded { .. }
        | DbMsg::SetCell { .. }
        | DbMsg::InsertRow(..)
        | DbMsg::DeleteRow { .. }
        | DbMsg::Discard(..)
        | DbMsg::Post(..)
        | DbMsg::Posted { .. }) => data::data(s, d, &mut fx, msg),
        msg @ (DbMsg::ExportOpen(..)
        | DbMsg::ExportClose(..)
        | DbMsg::ExportRun(..)
        | DbMsg::ExportResult { .. }
        | DbMsg::ExportProgress { .. }
        | DbMsg::Exported { .. }
        | DbMsg::ImportOpen(..)
        | DbMsg::ImportLoaded { .. }
        | DbMsg::ImportClose(..)
        | DbMsg::ImportRun(..)
        | DbMsg::Imported { .. }) => io::io(s, d, &mut fx, msg),
        msg @ (DbMsg::QueryNew(..)
        | DbMsg::QueryClose { .. }
        | DbMsg::QuerySelect { .. }
        | DbMsg::QueryResultTab { .. }
        | DbMsg::QueryRun { .. }
        | DbMsg::QueryRunOne { .. }
        | DbMsg::QueryDone { .. }
        | DbMsg::Cancel(..)
        | DbMsg::ConfirmCancel(..)
        | DbMsg::ConfirmOk(..)) => query::query(s, d, &mut fx, msg),
        m @ (DbMsg::DumpOpen { .. }
        | DbMsg::DumpClose(_)
        | DbMsg::DumpRun(_)
        | DbMsg::DumpProgress { .. }
        | DbMsg::Dumped { .. }
        | DbMsg::RunFileOpen { .. }
        | DbMsg::RunFileLoaded { .. }
        | DbMsg::RunFileRun(_)
        | DbMsg::RunFileProgress { .. }
        | DbMsg::RunFileDone { .. }
        | DbMsg::RunFileClose(_)
        | DbMsg::ZipChoose { .. }
        | DbMsg::ZipPick { .. }) => {
            crate::db_dump::update(s, d, &mut fx, id, m);
        }
        msg @ (DbMsg::StructureEdit(..)
        | DbMsg::StructureDiscard(..)
        | DbMsg::StructureSave(..)
        | DbMsg::NewTable { .. }
        | DbMsg::NewTableCancel(..)
        | DbMsg::NewTableSave(..)
        | DbMsg::RenameTable(..)
        | DbMsg::RenameCancel(..)
        | DbMsg::RenameSave(..)
        | DbMsg::TruncateTable { .. }
        | DbMsg::DropTable { .. }
        | DbMsg::DdlDone { .. }) => structure::structure(s, d, &mut reopen, &mut fx, msg),
    }
    if connect_now {
        fx.extend(update(
            sessions,
            drafts,
            next_id,
            host_entry,
            DbMsg::Connect(id),
        ));
    }
    if let Some((table, tab)) = reopen {
        let mut more = update(
            sessions,
            drafts,
            next_id,
            host_entry,
            DbMsg::SelectTable { id, table },
        );
        fx.append(&mut more);
        if let Some(s) = sessions.iter_mut().find(|s| s.id == id) {
            s.tab = if tab == DbTab::Table {
                DbTab::Table
            } else {
                DbTab::Data
            };
        }
    }
    fx
}

fn select_database(s: &mut DbSession, database: &str, fx: &mut Vec<DbEffect>) {
    let id = s.id;
    let engine = s.engine();
    s.current = Some((database.to_string(), String::new()));
    if s.tab == DbTab::Host {
        s.tab = DbTab::Database;
    }
    let Some(node) = s.node_mut(database) else {
        return;
    };
    if node.loading {
        return;
    }
    node.loading = true;
    if engine.has_schemas() {
        job(
            fx,
            id,
            DbJob::Schemas {
                database: database.to_string(),
            },
        );
    } else {
        job(
            fx,
            id,
            DbJob::Tables {
                database: database.to_string(),
                schema: String::new(),
            },
        );
    }
}

fn select_schema(s: &mut DbSession, database: &str, schema: &str, fx: &mut Vec<DbEffect>) {
    let id = s.id;
    s.current = Some((database.to_string(), schema.to_string()));
    if s.tab == DbTab::Host {
        s.tab = DbTab::Database;
    }
    if let Some(x) = s.schema_mut(database, schema) {
        x.loading = true;
    }
    job(
        fx,
        id,
        DbJob::Tables {
            database: database.to_string(),
            schema: schema.to_string(),
        },
    );
}

fn run_query(s: &mut DbSession, tab: usize, statements: Vec<String>, fx: &mut Vec<DbEffect>) {
    let Some(q) = s.queries.get_mut(tab) else {
        return;
    };
    q.running = true;
    q.results.clear();
    let (database, schema) = s.current.clone().unwrap_or_default();
    job(
        fx,
        s.id,
        DbJob::Run {
            tab,
            database,
            schema,
            statements,
        },
    );
}

fn msg_id(msg: &DbMsg) -> DbId {
    use DbMsg::*;
    match msg {
        Open(_) | Restore { .. } => 0,
        Loaded { id, .. }
        | EnvUser { id, .. }
        | Connected { id, .. }
        | Forgotten { id, .. }
        | ReadOnlySet { id, .. }
        | DatabasesLoaded { id, .. }
        | SelectDatabase { id, .. }
        | SchemasLoaded { id, .. }
        | SelectSchema { id, .. }
        | TablesLoaded { id, .. }
        | SelectTable { id, .. }
        | InfoLoaded { id, .. }
        | DataSort { id, .. }
        | DataPage { id, .. }
        | DataLimit { id, .. }
        | PageLoaded { id, .. }
        | SetHidden { id, .. }
        | HiddenLoaded { id, .. }
        | ExportProgress { id, .. }
        | ExportResult { id, .. }
        | DumpOpen { id, .. }
        | DumpProgress { id, .. }
        | Dumped { id, .. }
        | RunFileOpen { id, .. }
        | RunFileLoaded { id, .. }
        | RunFileProgress { id, .. }
        | RunFileDone { id, .. }
        | ZipChoose { id, .. }
        | ZipPick { id, .. }
        | Exported { id, .. }
        | ImportLoaded { id, .. }
        | Imported { id, .. }
        | SetCell { id, .. }
        | DeleteRow { id, .. }
        | Posted { id, .. }
        | QueryClose { id, .. }
        | QuerySelect { id, .. }
        | QueryResultTab { id, .. }
        | QueryRun { id, .. }
        | QueryRunOne { id, .. }
        | QueryDone { id, .. }
        | NewTable { id, .. }
        | TruncateTable { id, .. }
        | DropTable { id, .. }
        | LogLoaded { id, .. }
        | DdlDone { id, .. } => *id,
        Connect(id)
        | Close(id)
        | Reconnect(id)
        | Forget(id)
        | SetReadOnly(id, _)
        | Refresh(id)
        | Tab(id, _)
        | DataReload(id)
        | DataGo(id)
        | DataMore(id)
        | ExportOpen(id)
        | ExportClose(id)
        | ExportRun(id)
        | DumpClose(id)
        | DumpRun(id)
        | RunFileRun(id)
        | RunFileClose(id)
        | ImportOpen(id)
        | ImportClose(id)
        | ImportRun(id)
        | DataApplyFilter(id)
        | InsertRow(id)
        | Discard(id)
        | Post(id)
        | QueryNew(id)
        | Cancel(id)
        | ConfirmOk(id)
        | ConfirmCancel(id)
        | StructureEdit(id)
        | StructureDiscard(id)
        | StructureSave(id)
        | NewTableCancel(id)
        | NewTableSave(id)
        | RenameTable(id)
        | RenameCancel(id)
        | LogClear(id)
        | LogExport(id)
        | RenameSave(id) => *id,
    }
}

/// Run statements of the Query tab: Read-only refuses changes, dangerous
/// statements ask first.
fn query_run(s: &mut DbSession, engine: Engine, fx: &mut Vec<DbEffect>, statements: Vec<String>) {
    let tab = s.query_tab;
    if s.queries.get(tab).is_none_or(|q| q.running) {
        return;
    }
    if statements.is_empty() {
        s.notice = Some("Nothing to run".into());
        return;
    }
    if s.read_only
        && let Some(w) = statements.iter().find(|st| !sql::is_read_only(engine, st))
    {
        s.queries[tab].results = vec![ResultSet {
            statement: w.clone(),
            error: Some(
                "Read-only is on: only SELECT, SHOW, DESCRIBE, EXPLAIN and WITH run. Switch Read-only off to change data."
                    .into(),
            ),
            ..Default::default()
        }];
        return;
    }
    let reasons: Vec<String> = statements
        .iter()
        .filter_map(|st| sql::danger(engine, st))
        .collect();
    if reasons.is_empty() {
        run_query(s, tab, statements, fx);
    } else {
        s.confirm = Some(DbConfirm::Query {
            tab,
            statements,
            reasons,
        });
    }
}

/// What closing this window would throw away (#99), one line each.
pub fn unsaved(s: &DbSession, d: &DbDraft) -> Vec<String> {
    let mut v = Vec::new();
    if !s.data.edits.is_empty() {
        v.push(format!(
            "{} changed row(s) in the Data grid, not posted",
            s.data.edits.count()
        ));
    }
    if d.structure.is_some() {
        v.push("Structure editor changes, not run".into());
    }
    if d.new_table.is_some() {
        v.push("New table, not created".into());
    }
    if d.rename.is_some() {
        v.push("Table rename, not run".into());
    }
    if s.confirm.is_some() {
        v.push("SQL waiting for Run".into());
    }
    if s.run_file.as_ref().is_some_and(|r| r.done.is_none()) {
        v.push("SQL file waiting for Run".into());
    }
    let typed = d.queries.iter().filter(|q| !q.trim().is_empty()).count();
    if typed > 0 {
        v.push(format!("{typed} query tab(s) with text"));
    }
    if s.status == DbStatus::Login && !d.password.is_empty() {
        v.push("Connect form with a typed password".into());
    }
    v
}

/// First words of a statement for the log's title line: `UPDATE `items``.
pub fn sql_title(statement: &str) -> String {
    let one: String = statement.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > 80 {
        format!("{}…", one.chars().take(79).collect::<String>())
    } else {
        one
    }
}

/// An SQL log line matches the filter text (every word, any case).
pub fn log_matches(e: &LogEntry, filter: &str) -> bool {
    crate::state::matches_query(
        &format!("{} {} {} {}", e.title, e.detail, e.database, e.error),
        filter,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn log_sql(
    s: &mut DbSession,
    d: &DbDraft,
    fx: &mut Vec<DbEffect>,
    run: &RunningLog,
    outcome: Outcome,
    rows: Option<u64>,
    error: String,
    millis: Option<u64>,
) {
    let e = LogEntry {
        at: None,
        kind: LogKind::Sql,
        host: s.target.host.clone(),
        target: s.target.key(),
        title: telepad_domain::history::mask_secrets(&run.title),
        detail: telepad_domain::history::mask_secrets(&run.statements.join(";\n")),
        outcome,
        error,
        rows,
        duration_ms: millis,
        method: s.engine().as_str().to_string(),
        user: d.user.trim().to_string(),
        database: run.database.clone(),
        ..Default::default()
    };
    s.log.push(e.clone());
    fx.push(DbEffect::Log(e));
}
