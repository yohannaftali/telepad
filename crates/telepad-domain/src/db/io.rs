//! Table export and import (#139): formats, column mapping and the INSERTs.

use std::path::Path;

use super::compress::Compression;

use super::sql::{self};
use super::{Column, Engine, Statement, TableRef};

/// File format of an export / import.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Format {
    #[default]
    Csv,
    Sql,
    Xlsx,
}

impl Format {
    pub const ALL: [Format; 3] = [Format::Csv, Format::Sql, Format::Xlsx];
    pub fn title(self) -> &'static str {
        match self {
            Format::Csv => "CSV",
            Format::Sql => "SQL (INSERT)",
            Format::Xlsx => "Excel (.xlsx)",
        }
    }
    pub fn ext(self) -> &'static str {
        match self {
            Format::Csv => "csv",
            Format::Sql => "sql",
            Format::Xlsx => "xlsx",
        }
    }
    /// By file name, for import; `.gz` / `.zip` after it are looked through
    /// (`a.sql.gz` is SQL). A bare `.gz` / `.zip` is taken as SQL.
    pub fn of_path(p: &Path) -> Option<Format> {
        let name = p.file_name()?.to_string_lossy().into_owned();
        let (c, base) = Compression::of_name(&name);
        let ext = Path::new(base)
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase());
        match ext.as_deref() {
            Some("csv" | "tsv" | "txt") => Some(Format::Csv),
            Some("sql") => Some(Format::Sql),
            Some("xlsx" | "xlsm" | "xls" | "ods") if c == Compression::None => Some(Format::Xlsx),
            _ if c != Compression::None => Some(Format::Sql),
            _ => None,
        }
    }

    /// Entries of a zip this format reads.
    pub fn zip_exts(self) -> &'static [&'static str] {
        match self {
            Format::Csv => &[".csv", ".tsv", ".txt"],
            Format::Sql => &[".sql"],
            Format::Xlsx => &[],
        }
    }

    /// Can be written gzip / zip compressed (Excel is a zip already).
    pub fn compressible(self) -> bool {
        self != Format::Xlsx
    }
}

/// Which rows an export takes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    Filtered,
    Table,
    Page,
}

impl Scope {
    pub const ALL: [Scope; 3] = [Scope::Filtered, Scope::Table, Scope::Page];
    pub fn title(self) -> &'static str {
        match self {
            Scope::Filtered => "Filtered rows (all pages)",
            Scope::Table => "Whole table",
            Scope::Page => "This page",
        }
    }
}

/// What the user chose in the Export dialog.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExportSpec {
    pub format: Format,
    pub scope: Scope,
    /// CSV field separator.
    pub semicolon: bool,
    /// SQL: a `CREATE TABLE` first (the server's own text, when known).
    pub create: Option<String>,
    /// Columns written, in order (the shown ones, or all).
    pub columns: Vec<String>,
    /// CSV / SQL: gzip or zip (#244).
    pub compression: Compression,
}

impl ExportSpec {
    /// File name for `base` (`items` → `items.sql.gz`).
    pub fn file_name(&self, base: &str) -> String {
        format!(
            "{base}.{}{}",
            self.format.ext(),
            self.compression().suffix()
        )
    }

    /// The compression actually used (none for Excel).
    pub fn compression(&self) -> Compression {
        if self.format.compressible() {
            self.compression
        } else {
            Compression::None
        }
    }
}

/// A finished export: rows written, values cut to the grid's size, the file
/// name, and its size before / after compression.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExportDone {
    pub rows: u64,
    pub cut: u64,
    pub file: String,
    pub raw: u64,
    pub stored: u64,
}

/// A file read for import: its column names and rows (`None` = NULL / empty
/// cell), or SQL statements.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ImportFile {
    pub format: Format,
    pub headers: Vec<String>,
    pub rows: Vec<Vec<Option<String>>>,
    /// SQL: the INSERT statements for the table, and the ones refused
    /// (anything else, or another table).
    pub statements: Vec<String>,
    pub refused: Vec<String>,
}

/// File column → table column (by name, case ignored); `None` = not imported.
pub fn auto_map(headers: &[String], columns: &[Column]) -> Vec<Option<String>> {
    headers
        .iter()
        .map(|h| {
            columns
                .iter()
                .find(|c| c.name.eq_ignore_ascii_case(h.trim()))
                .map(|c| c.name.clone())
        })
        .collect()
}

/// One `INSERT` per row with the mapped columns, values bound (never pasted
/// into the SQL).
pub fn import_statements(
    engine: Engine,
    table: &TableRef,
    columns: &[Column],
    map: &[Option<String>],
    rows: &[Vec<Option<String>>],
) -> Vec<Statement> {
    rows.iter()
        .map(|row| {
            let values: Vec<(String, Option<String>)> = map
                .iter()
                .enumerate()
                .filter_map(|(i, m)| {
                    m.as_ref()
                        .map(|c| (c.clone(), row.get(i).cloned().flatten()))
                })
                .collect();
            sql::insert_row(engine, table, columns, &values)
        })
        .collect()
}
