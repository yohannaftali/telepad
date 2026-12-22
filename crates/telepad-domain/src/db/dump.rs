//! Export database (#244): what to dump and how far it is.

use super::compress::Compression;

/// What the Export database dialog chose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DumpSpec {
    pub database: String,
    /// PostgreSQL schema (empty for MySQL).
    pub schema: String,
    /// Base tables to dump, in order.
    pub tables: Vec<String>,
    pub structure: bool,
    pub data: bool,
    pub views: bool,
    pub routines: bool,
    pub triggers: bool,
    /// MySQL / MariaDB scheduled events.
    pub events: bool,
    /// `DROP … IF EXISTS` before each `CREATE`.
    pub drop_first: bool,
    /// `CREATE DATABASE` + `USE` (PostgreSQL: `CREATE SCHEMA`) first.
    pub create_database: bool,
    /// Keep `DEFINER=` of views, routines, triggers and events.
    pub keep_definer: bool,
    pub rows_per_insert: usize,
    pub compression: Compression,
}

impl Default for DumpSpec {
    fn default() -> Self {
        Self {
            database: String::new(),
            schema: String::new(),
            tables: Vec::new(),
            structure: true,
            data: true,
            views: true,
            routines: true,
            triggers: true,
            events: true,
            drop_first: false,
            create_database: false,
            keep_definer: false,
            rows_per_insert: DEFAULT_ROWS_PER_INSERT,
            compression: Compression::Gzip,
        }
    }
}

pub const DEFAULT_ROWS_PER_INSERT: usize = 100;

impl DumpSpec {
    /// Suggested file name: `shop.sql.gz`, `crm.public.sql`.
    pub fn file_name(&self) -> String {
        let base = if self.schema.is_empty() {
            self.database.clone()
        } else {
            format!("{}.{}", self.database, self.schema)
        };
        let base: String = base
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || "._-".contains(c) {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        format!("{base}.sql{}", self.compression.suffix())
    }
}

/// Where a running dump is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DumpProgress {
    /// What is being read (`items`, `views`, …).
    pub what: String,
    /// Tables finished, of `tables`.
    pub done: usize,
    pub tables: usize,
    pub rows: u64,
    /// Bytes written so far (before compression).
    pub bytes: u64,
}

/// A finished dump.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DumpDone {
    pub file: String,
    pub tables: usize,
    pub rows: u64,
    pub views: usize,
    pub routines: usize,
    pub triggers: usize,
    pub events: usize,
    /// Objects whose definition the server did not show (privileges).
    pub skipped: Vec<String>,
    /// Objects whose body names the dumped database: after a restore into
    /// another database they still use it.
    pub notes: Vec<String>,
    pub raw: u64,
    pub stored: u64,
}
