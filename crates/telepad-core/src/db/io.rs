//! Export and import of table data (#139): SQL `INSERT`s, CSV and Excel.
//!
//! Export writes rows batch by batch (the caller pages through the table)
//! into `<file>.telepad-part`, renamed when complete; CSV and SQL may be
//! gzip / zip compressed (#244). Import reads a file (also `.gz` / `.zip`,
//! recognised by content) into rows, maps its columns to the table's and
//! builds one `INSERT` per row with bound values; a SQL file is taken only
//! for its `INSERT`s into the chosen table.

pub use telepad_domain::db::io::*;

use std::io::Write;
use std::path::Path;

use super::compress::{self, OpenError, Sink};

use super::sql::{self, quote_ident, quote_str, table_path};
use super::{Cell, Engine, TableRef};

/// A spreadsheet would run a text cell that starts like a formula (#111):
/// prefix it with `'`. Numbers (also negative ones) stay as they are.
fn defuse(s: &str) -> std::borrow::Cow<'_, str> {
    if s.starts_with(['=', '+', '-', '@', '\t', '\r']) && s.trim().parse::<f64>().is_err() {
        format!("'{s}").into()
    } else {
        s.into()
    }
}

/// Writes an export. `rows` may be called many times (one page each).
pub struct Exporter {
    target: std::path::PathBuf,
    engine: Engine,
    table: TableRef,
    spec: ExportSpec,
    /// Positions of the written columns in the grid's columns.
    pick: Vec<usize>,
    out: Out,
    /// Rows written, and values that were cut to the grid's cell size.
    pub rows: u64,
    pub cut: u64,
}

enum Out {
    Csv(Box<csv::Writer<Sink>>),
    Sql(Box<Sink>),
    Xlsx(Box<rust_xlsxwriter::Workbook>, u32),
}

impl Exporter {
    /// Start an export of `grid_columns` into `target`.
    pub fn create(
        target: &Path,
        engine: Engine,
        table: &TableRef,
        grid_columns: &[String],
        spec: ExportSpec,
    ) -> Result<Self, String> {
        let pick: Vec<usize> = spec
            .columns
            .iter()
            .filter_map(|c| grid_columns.iter().position(|g| g == c))
            .collect();
        if pick.is_empty() {
            return Err("No columns to export".into());
        }
        let names: Vec<&str> = pick.iter().map(|&i| grid_columns[i].as_str()).collect();
        let err = |e: &dyn std::fmt::Display| format!("{}: {e}", target.display());
        let entry = format!("{}.{}", table.table, spec.format.ext());
        let out = match spec.format {
            Format::Csv => {
                let f = Sink::create(target, spec.compression(), &entry)?;
                let mut w = csv::WriterBuilder::new()
                    .delimiter(if spec.semicolon { b';' } else { b',' })
                    .from_writer(f);
                w.write_record(&names).map_err(|e| err(&e))?;
                Out::Csv(Box::new(w))
            }
            Format::Sql => {
                let mut w = Sink::create(target, spec.compression(), &entry)?;
                writeln!(w, "-- Telepad export of {}\n", table_path(engine, table))
                    .map_err(|e| err(&e))?;
                if let Some(c) = spec.create.as_ref().filter(|c| !c.trim().is_empty()) {
                    writeln!(w, "{};\n", c.trim().trim_end_matches(';')).map_err(|e| err(&e))?;
                }
                Out::Sql(Box::new(w))
            }
            Format::Xlsx => {
                let mut wb = rust_xlsxwriter::Workbook::new();
                let bold = rust_xlsxwriter::Format::new().set_bold();
                let ws = wb
                    .add_worksheet_with_constant_memory()
                    .map_err(|e| err(&e))?;
                let sheet: String = table.table.chars().take(31).collect();
                let _ = ws.set_name(sheet.replace(['[', ']', ':', '*', '?', '/', '\\'], "_"));
                for (c, n) in names.iter().enumerate() {
                    ws.write_string_with_format(0, c as u16, *n, &bold)
                        .map_err(|e| err(&e))?;
                }
                Out::Xlsx(Box::new(wb), 1)
            }
        };
        Ok(Self {
            target: target.to_path_buf(),
            engine,
            table: table.clone(),
            spec,
            pick,
            out,
            rows: 0,
            cut: 0,
        })
    }

    /// Write one batch of rows (cells in the grid's column order).
    pub fn rows(&mut self, rows: &[Vec<Cell>], grid_columns: &[String]) -> Result<(), String> {
        let err = |e: &dyn std::fmt::Display| e.to_string();
        for row in rows {
            let cells: Vec<&Cell> = self.pick.iter().filter_map(|&i| row.get(i)).collect();
            self.cut += cells
                .iter()
                .filter(|c| matches!(c, Cell::Long(..) | Cell::Bytes(..)))
                .count() as u64;
            match &mut self.out {
                Out::Csv(w) => {
                    let v: Vec<String> = cells
                        .iter()
                        .map(|c| {
                            c.as_value()
                                .map(|s| defuse(s).into_owned())
                                .unwrap_or_default()
                        })
                        .collect();
                    w.write_record(&v).map_err(|e| err(&e))?;
                }
                Out::Sql(w) => {
                    let names: Vec<String> = self
                        .pick
                        .iter()
                        .map(|&i| quote_ident(self.engine, &grid_columns[i]))
                        .collect();
                    let vals: Vec<String> = cells
                        .iter()
                        .map(|c| match c.as_value() {
                            Some(v) => quote_str(self.engine, v),
                            None => "NULL".into(),
                        })
                        .collect();
                    writeln!(
                        w,
                        "INSERT INTO {} ({}) VALUES ({});",
                        table_path(self.engine, &self.table),
                        names.join(", "),
                        vals.join(", ")
                    )
                    .map_err(|e| err(&e))?;
                }
                Out::Xlsx(wb, next) => {
                    let ws = wb.worksheet_from_index(0).map_err(|e| err(&e))?;
                    for (c, cell) in cells.iter().enumerate() {
                        let Some(v) = cell.as_value() else { continue };
                        // Numbers as numbers (not codes with leading zeros).
                        let num = v.trim().parse::<f64>().ok().filter(|n| {
                            n.is_finite()
                                && !(v.starts_with('0') && v.len() > 1 && !v.starts_with("0."))
                        });
                        match num {
                            Some(n) => ws.write_number(*next, c as u16, n),
                            None => ws.write_string(*next, c as u16, v),
                        }
                        .map_err(|e| err(&e))?;
                    }
                    *next += 1;
                }
            }
            self.rows += 1;
        }
        Ok(())
    }

    /// Finish the file and move it into place.
    pub fn finish(self) -> Result<ExportDone, String> {
        let err = |e: &dyn std::fmt::Display| format!("{}: {e}", self.target.display());
        let written = match self.out {
            Out::Csv(w) => w
                .into_inner()
                .map_err(|e| err(&e.error().to_string()))?
                .finish()?,
            Out::Sql(w) => (*w).finish()?,
            Out::Xlsx(mut wb, _) => {
                let part = format!("{}.telepad-part", self.target.display());
                wb.save(&part).map_err(|e| err(&e))?;
                if self.target.exists() {
                    std::fs::remove_file(&self.target).map_err(|e| err(&e))?;
                }
                std::fs::rename(&part, &self.target).map_err(|e| err(&e))?;
                let n = std::fs::metadata(&self.target)
                    .map(|m| m.len())
                    .unwrap_or_default();
                compress::Written { raw: n, stored: n }
            }
        };
        Ok(ExportDone {
            rows: self.rows,
            cut: self.cut,
            file: self
                .target
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            raw: written.raw,
            stored: written.stored,
        })
    }

    /// Give up: the part file goes.
    pub fn abort(self) {
        match self.out {
            Out::Csv(w) => {
                if let Ok(s) = w.into_inner() {
                    s.abort();
                }
            }
            Out::Sql(w) => (*w).abort(),
            Out::Xlsx(..) => {}
        }
        let _ = std::fs::remove_file(format!("{}.telepad-part", self.target.display()));
    }

    pub fn spec(&self) -> &ExportSpec {
        &self.spec
    }
}

/// Most rows one import takes (it runs in one transaction).
pub const MAX_IMPORT_ROWS: usize = 200_000;

/// Most bytes a CSV / SQL import reads (after unpacking).
pub const MAX_IMPORT_BYTES: u64 = 1 << 30;

/// Read a file for import into `table`; `entry` picks the file inside a zip
/// that holds several ([`OpenError::Choose`]).
pub fn read_import(
    path: &Path,
    entry: Option<&str>,
    engine: Engine,
    table: &TableRef,
) -> Result<ImportFile, OpenError> {
    let format = Format::of_path(path).ok_or_else(|| {
        "Choose a .csv, .tsv, .sql, .xlsx, .xls or .ods file (CSV / SQL also .gz / .zip)"
            .to_string()
    })?;
    let err = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    // Content decides: a CSV / SQL name may hide gzip or zip.
    let text = |format: Format| -> Result<String, OpenError> {
        let o = compress::read(path, entry, format.zip_exts(), MAX_IMPORT_BYTES)?;
        Ok(compress::text(o.bytes).map_err(|e| err(&e))?)
    };
    match format {
        Format::Csv => {
            let text = text(format)?;
            let first = text.lines().next().unwrap_or("");
            let delim = (*b"\t;,")
                .into_iter()
                .max_by_key(|d| first.bytes().filter(|b| b == d).count())
                .unwrap_or(b',');
            let mut r = csv::ReaderBuilder::new()
                .delimiter(delim)
                .flexible(true)
                .from_reader(text.as_bytes());
            let headers: Vec<String> = r
                .headers()
                .map_err(|e| err(&e))?
                .iter()
                .map(|h| h.trim().to_string())
                .collect();
            let mut rows = Vec::new();
            for rec in r.records() {
                let rec = rec.map_err(|e| err(&e))?;
                rows.push(
                    rec.iter()
                        .map(|v| (!v.is_empty()).then(|| v.to_string()))
                        .collect(),
                );
                if rows.len() > MAX_IMPORT_ROWS {
                    return Err(format!("More than {MAX_IMPORT_ROWS} rows; split the file").into());
                }
            }
            Ok(ImportFile {
                format,
                headers,
                rows,
                ..Default::default()
            })
        }
        Format::Xlsx => {
            use calamine::{Reader, open_workbook_auto};
            let mut wb = open_workbook_auto(path).map_err(|e| err(&e))?;
            let range = wb
                .worksheet_range_at(0)
                .ok_or_else(|| "The workbook has no sheet".to_string())?
                .map_err(|e| err(&e))?;
            let mut it = range.rows();
            let headers: Vec<String> = it
                .next()
                .map(|r| r.iter().map(|c| c.to_string().trim().to_string()).collect())
                .unwrap_or_default();
            let mut rows = Vec::new();
            for r in it {
                rows.push(
                    r.iter()
                        .map(|c| {
                            let s = c.to_string();
                            (!s.is_empty()).then_some(s)
                        })
                        .collect(),
                );
                if rows.len() > MAX_IMPORT_ROWS {
                    return Err(format!("More than {MAX_IMPORT_ROWS} rows; split the file").into());
                }
            }
            Ok(ImportFile {
                format,
                headers,
                rows,
                ..Default::default()
            })
        }
        Format::Sql => {
            let text = text(format)?;
            let (statements, refused) = sql_inserts(engine, &text, table);
            Ok(ImportFile {
                format,
                statements,
                refused,
                ..Default::default()
            })
        }
    }
}

/// The statements of a SQL file that are `INSERT INTO` the chosen table
/// (by its name, quoted or not, with or without database / schema); every
/// other statement is refused (#139: import adds rows, nothing else).
pub fn sql_inserts(engine: Engine, text: &str, table: &TableRef) -> (Vec<String>, Vec<String>) {
    let mut ok = Vec::new();
    let mut refused = Vec::new();
    for r in sql::split_statements(engine, text) {
        let st = text[r].trim();
        if st.is_empty() {
            continue;
        }
        if insert_target(st).is_some_and(|t| t.eq_ignore_ascii_case(&table.table)) {
            ok.push(st.to_string());
        } else {
            refused.push(st.chars().take(120).collect());
        }
    }
    (ok, refused)
}

/// The table name (last part, unquoted) of `INSERT INTO a.b (…)`.
fn insert_target(st: &str) -> Option<String> {
    let body = strip_comments(st);
    let mut words = body.split_whitespace();
    if !words.next()?.eq_ignore_ascii_case("insert") {
        return None;
    }
    let mut w = words.next()?;
    if w.eq_ignore_ascii_case("ignore") {
        w = words.next()?;
    }
    if !w.eq_ignore_ascii_case("into") {
        return None;
    }
    let name = words.next()?;
    let name = name.split('(').next()?;
    let last = name.rsplit('.').next()?;
    Some(last.trim_matches(['`', '"', '[', ']']).to_string())
}

fn strip_comments(st: &str) -> String {
    st.lines()
        .map(|l| l.split("--").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Column;
    use crate::db::compress::Compression;

    #[test]
    fn sql_import_takes_only_inserts_into_the_table() {
        let text = "-- dump\nINSERT INTO `items` (id) VALUES (1),(2);\n\
                    insert into shop.items values (3);\n\
                    INSERT INTO other (id) VALUES (9);\n\
                    DROP TABLE items;\n\
                    UPDATE items SET id = 0;";
        let (ok, refused) = sql_inserts(Engine::MySql, text, &t());
        assert_eq!(ok.len(), 2);
        assert_eq!(refused.len(), 3);
        assert!(refused.iter().any(|r| r.starts_with("DROP TABLE")));

        // #243: DELIMITER lines vanish, routines are refused whole.
        let text = "DELIMITER //\nCREATE PROCEDURE p() BEGIN INSERT INTO items VALUES (5); END//\n\
                    DELIMITER ;\nINSERT INTO items VALUES (4);";
        let (ok, refused) = sql_inserts(Engine::MySql, text, &t());
        assert_eq!(ok, ["INSERT INTO items VALUES (4)"]);
        assert_eq!(refused.len(), 1);
        assert!(refused[0].starts_with("CREATE PROCEDURE p()"));
    }

    fn t() -> TableRef {
        TableRef {
            database: "shop".into(),
            schema: String::new(),
            table: "items".into(),
        }
    }

    fn dir(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("telepad-io-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn rows() -> Vec<Vec<Cell>> {
        vec![
            vec![
                Cell::Text("1".into()),
                Cell::Text("Widget, large".into()),
                Cell::Text("-5".into()),
            ],
            vec![
                Cell::Text("2".into()),
                Cell::Text("=HYPERLINK(1)".into()),
                Cell::Null,
            ],
        ]
    }

    fn cols() -> Vec<String> {
        vec!["id".into(), "name".into(), "qty".into()]
    }

    #[test]
    fn exports_csv_sql_and_xlsx() {
        let d = dir("export");
        let spec = |format| ExportSpec {
            format,
            columns: vec!["id".into(), "name".into(), "qty".into()],
            create: Some("CREATE TABLE items (id int)".into()),
            ..Default::default()
        };
        // CSV: quoted, formulas defused, numbers kept.
        let p = d.join("a.csv");
        let mut e = Exporter::create(&p, Engine::MySql, &t(), &cols(), spec(Format::Csv)).unwrap();
        e.rows(&rows(), &cols()).unwrap();
        let done = e.finish().unwrap();
        assert_eq!((done.rows, done.cut, done.file.as_str()), (2, 0, "a.csv"));
        assert_eq!(done.raw, done.stored);
        let text = std::fs::read_to_string(&p).unwrap();
        assert_eq!(
            text,
            "id,name,qty\n1,\"Widget, large\",-5\n2,'=HYPERLINK(1),\n"
        );
        assert!(!d.join("a.csv.telepad-part").exists());
        // SQL: quoted names and values, NULL, the CREATE TABLE first.
        let p = d.join("a.sql");
        let mut e = Exporter::create(&p, Engine::MySql, &t(), &cols(), spec(Format::Sql)).unwrap();
        e.rows(&rows(), &cols()).unwrap();
        e.finish().unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.contains("CREATE TABLE items (id int);"));
        assert!(text.contains(
            "INSERT INTO `shop`.`items` (`id`, `name`, `qty`) VALUES ('2', '=HYPERLINK(1)', NULL);"
        ));
        // Excel: readable back with the same values.
        let p = d.join("a.xlsx");
        let mut e = Exporter::create(&p, Engine::MySql, &t(), &cols(), spec(Format::Xlsx)).unwrap();
        e.rows(&rows(), &cols()).unwrap();
        e.finish().unwrap();
        let back = read_import(&p, None, Engine::MySql, &t()).unwrap();
        assert_eq!(back.headers, cols());
        assert_eq!(back.rows.len(), 2);
        assert_eq!(back.rows[0][1].as_deref(), Some("Widget, large"));
        assert_eq!(back.rows[0][2].as_deref(), Some("-5"));
        assert_eq!(back.rows[1][2], None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn imports_csv_with_a_column_map_and_bound_values() {
        let d = dir("import");
        let p = d.join("in.csv");
        std::fs::write(&p, "\u{feff}ID;Name;extra\n7;O'Brien;x\n8;;y\n").unwrap();
        let f = read_import(&p, None, Engine::MySql, &t()).unwrap();
        assert_eq!(f.headers, ["ID", "Name", "extra"]);
        assert_eq!(f.rows[1][1], None, "an empty cell is NULL");
        let table_cols = vec![
            Column {
                name: "id".into(),
                ..Default::default()
            },
            Column {
                name: "name".into(),
                ..Default::default()
            },
        ];
        let map = auto_map(&f.headers, &table_cols);
        assert_eq!(map, [Some("id".into()), Some("name".into()), None]);
        let st = import_statements(Engine::MySql, &t(), &table_cols, &map, &f.rows);
        assert_eq!(
            st[0].sql,
            "INSERT INTO `shop`.`items` (`id`, `name`) VALUES (?, ?)"
        );
        assert_eq!(st[0].params, [Some("7".into()), Some("O'Brien".into())]);
        assert_eq!(st[1].params, [Some("8".into()), None]);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// #244: SQL and CSV exports gzip / zip compressed, read back by content.
    /// The older formats too, and a damaged file is an error, never a panic (#312).
    #[test]
    fn imports_xls_and_ods_and_refuses_damaged_ones() {
        let d = dir("old-formats");
        for name in ["items.xls", "items.ods"] {
            let src = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/import")
                .join(name);
            let f = read_import(&src, None, Engine::MySql, &t()).unwrap();
            assert_eq!(f.headers, cols(), "{name}");
            assert_eq!(f.rows.len(), 2, "{name}");
            assert_eq!(f.rows[0][1].as_deref(), Some("Widget, large"), "{name}");
            assert_eq!(f.rows[0][2].as_deref(), Some("-5"), "{name}");
            assert_eq!(f.rows[1][1].as_deref(), Some("Café ü"), "{name}");
            assert_eq!(f.rows[1][2], None, "{name}");

            let good = std::fs::read(&src).unwrap();
            let p = d.join(name);
            for i in (0..good.len()).step_by(7) {
                let mut bad = good.clone();
                bad[i] = 0xff;
                std::fs::write(&p, &bad).unwrap();
                let _ = read_import(&p, None, Engine::MySql, &t());
                std::fs::write(&p, &good[..i]).unwrap();
                let _ = read_import(&p, None, Engine::MySql, &t());
            }
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn compressed_exports_round_trip_through_import() {
        let d = dir("gz");
        let spec = |format, compression| ExportSpec {
            format,
            columns: cols(),
            compression,
            ..Default::default()
        };
        assert_eq!(
            spec(Format::Sql, Compression::Gzip).file_name("items"),
            "items.sql.gz"
        );
        assert_eq!(
            spec(Format::Xlsx, Compression::Zip).file_name("items"),
            "items.xlsx"
        );
        for (c, name) in [
            (Compression::Gzip, "a.sql.gz"),
            (Compression::Zip, "a.sql.zip"),
        ] {
            let p = d.join(name);
            let mut e =
                Exporter::create(&p, Engine::MySql, &t(), &cols(), spec(Format::Sql, c)).unwrap();
            e.rows(&rows(), &cols()).unwrap();
            let done = e.finish().unwrap();
            assert_eq!(done.file, name);
            assert!(done.raw > 0 && done.stored > 0);
            let f = read_import(&p, None, Engine::MySql, &t()).unwrap();
            assert_eq!(f.format, Format::Sql);
            assert_eq!(f.statements.len(), 2);
            assert!(f.refused.is_empty());
        }
        let p = d.join("b.csv.zip");
        let mut e = Exporter::create(
            &p,
            Engine::MySql,
            &t(),
            &cols(),
            spec(Format::Csv, Compression::Zip),
        )
        .unwrap();
        e.rows(&rows(), &cols()).unwrap();
        e.finish().unwrap();
        let entries = compress::zip_entries(&p, Format::Csv.zip_exts()).unwrap();
        assert_eq!(entries, ["items.csv"]);
        let f = read_import(&p, None, Engine::MySql, &t()).unwrap();
        assert_eq!(f.headers, cols());
        assert_eq!(f.rows.len(), 2);
        // Cancel: no file, no part file.
        let p = d.join("c.sql.gz");
        let mut e = Exporter::create(
            &p,
            Engine::MySql,
            &t(),
            &cols(),
            spec(Format::Sql, Compression::Gzip),
        )
        .unwrap();
        e.rows(&rows(), &cols()).unwrap();
        e.abort();
        assert!(!p.exists() && !d.join("c.sql.gz.telepad-part").exists());
        assert_eq!(Format::of_path(Path::new("x.SQL.GZ")), Some(Format::Sql));
        assert_eq!(Format::of_path(Path::new("x.csv.zip")), Some(Format::Csv));
        assert_eq!(Format::of_path(Path::new("dump.zip")), Some(Format::Sql));
        assert_eq!(Format::of_path(Path::new("x.xlsx.gz")), Some(Format::Sql));
        assert_eq!(Format::of_path(Path::new("x.pdf")), None);
        let _ = std::fs::remove_dir_all(&d);
    }
}
