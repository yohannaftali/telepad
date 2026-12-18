//! Pure SQL text helpers: quoting, splitting a script into statements,
//! classifying statements (dangerous / read-only), and the SQL for browsing
//! and editing rows. No I/O; everything here is unit-tested.

use std::ops::Range;

use super::{Column, Engine, Statement, TableRef};

/// `name` quoted as an identifier: `` `a``b` `` (MySQL), `"a""b"` (PostgreSQL).
pub fn quote_ident(engine: Engine, name: &str) -> String {
    match engine {
        Engine::MySql => format!("`{}`", name.replace('`', "``")),
        Engine::Postgres => format!("\"{}\"", name.replace('"', "\"\"")),
    }
}

/// `s` as a string literal. MySQL also escapes backslashes (default SQL mode).
pub fn quote_str(engine: Engine, s: &str) -> String {
    match engine {
        Engine::MySql => format!("'{}'", s.replace('\\', "\\\\").replace('\'', "''")),
        Engine::Postgres => {
            if s.contains('\\') {
                // Standard strings would keep backslashes anyway; E'' makes it explicit.
                format!("E'{}'", s.replace('\\', "\\\\").replace('\'', "''"))
            } else {
                format!("'{}'", s.replace('\'', "''"))
            }
        }
    }
}

/// `` `db`.`table` `` / `"schema"."table"`.
pub fn table_path(engine: Engine, t: &TableRef) -> String {
    match engine {
        Engine::MySql => format!(
            "{}.{}",
            quote_ident(engine, &t.database),
            quote_ident(engine, &t.table)
        ),
        Engine::Postgres => format!(
            "{}.{}",
            quote_ident(engine, &t.schema),
            quote_ident(engine, &t.table)
        ),
    }
}

/// Byte ranges of the statements in `text`, without the terminator and
/// surrounding whitespace. Quotes, comments and PostgreSQL `$tag$` strings are
/// respected. MySQL / MariaDB scripts may change the terminator with the
/// client command `DELIMITER <token>` (#243, routine dumps): it counts only as
/// the first word of a statement, its line is never part of a range, and
/// `DELIMITER ;` restores `;`. MySQL executable comments (`/*!40101 … */`)
/// are statements, not comments.
pub fn split_statements(engine: Engine, text: &str) -> Vec<Range<usize>> {
    Splitter::new(engine, text).collect()
}

/// [`split_statements`] one statement at a time; [`Splitter::skip_to`] jumps
/// over text that is not SQL (the data of `COPY … FROM stdin`, #244).
pub struct Splitter<'a> {
    engine: Engine,
    text: &'a str,
    i: usize,
    start: usize,
    delim: &'a str,
    /// Nothing but whitespace and comments since `start`.
    blank: bool,
}

impl<'a> Splitter<'a> {
    pub fn new(engine: Engine, text: &'a str) -> Self {
        Self {
            engine,
            text,
            i: 0,
            start: 0,
            delim: ";",
            blank: true,
        }
    }

    /// Go on from byte `pos` (a char boundary) as if a statement ended there.
    pub fn skip_to(&mut self, pos: usize) {
        let pos = pos.min(self.text.len());
        self.i = pos;
        self.start = pos;
        self.blank = true;
    }

    /// The statement terminator in force (`;`, or what `DELIMITER` set).
    pub fn delimiter(&self) -> &str {
        self.delim
    }

    fn piece(&self, s: usize, e: usize) -> Option<Range<usize>> {
        let piece = &self.text[s..e];
        let lead = piece.len() - piece.trim_start().len();
        let trimmed = piece.trim();
        (!strip_comments(self.engine, trimmed).trim().is_empty())
            .then(|| s + lead..s + lead + trimmed.len())
    }
}

impl Iterator for Splitter<'_> {
    type Item = Range<usize>;

    fn next(&mut self) -> Option<Range<usize>> {
        let (engine, text) = (self.engine, self.text);
        let b = text.as_bytes();
        while self.i < b.len() {
            let i = self.i;
            if self.blank
                && engine == Engine::MySql
                && let Some((token, end)) = delimiter_command(text, i)
            {
                let found = self.piece(self.start, i);
                self.delim = token;
                self.i = end;
                self.start = end;
                if found.is_some() {
                    return found;
                }
                continue;
            }
            if b[i..].starts_with(self.delim.as_bytes()) {
                let found = self.piece(self.start, i);
                self.i = i + self.delim.len();
                self.start = self.i;
                self.blank = true;
                if found.is_some() {
                    return found;
                }
                continue;
            }
            self.i = match b[i] {
                b'\'' | b'"' | b'`' => {
                    self.blank = false;
                    skip_quoted(engine, b, i)
                }
                b'-' if b.get(i + 1) == Some(&b'-') => skip_line(b, i),
                b'#' if engine == Engine::MySql => skip_line(b, i),
                b'/' if b.get(i + 1) == Some(&b'*') => {
                    if engine == Engine::MySql && executable_comment(&b[i..]) {
                        self.blank = false;
                    }
                    match text[i + 2..].find("*/") {
                        Some(p) => i + 2 + p + 2,
                        None => b.len(),
                    }
                }
                b'$' if engine == Engine::Postgres => {
                    self.blank = false;
                    skip_dollar(text, i)
                }
                c => {
                    if !c.is_ascii_whitespace() {
                        self.blank = false;
                    }
                    i + 1
                }
            };
        }
        if self.start < b.len() {
            let found = self.piece(self.start, b.len());
            self.start = b.len();
            return found;
        }
        None
    }
}

/// `/*!` or `/*M!` (MariaDB): MySQL runs what is inside.
fn executable_comment(b: &[u8]) -> bool {
    b.starts_with(b"/*!") || b.starts_with(b"/*M!")
}

/// `DELIMITER <token>` starting at byte `i` (any case, followed by blanks and
/// a token on the same line): the token and where its line ends.
fn delimiter_command(text: &str, i: usize) -> Option<(&str, usize)> {
    const WORD: &str = "DELIMITER";
    let head = text.get(i..i + WORD.len())?;
    if !head.eq_ignore_ascii_case(WORD) {
        return None;
    }
    let after = &text[i + WORD.len()..];
    if !after.starts_with([' ', '\t']) {
        return None;
    }
    let line_end = after.find('\n').unwrap_or(after.len());
    let token = after[..line_end].split_whitespace().next()?;
    Some((token, i + WORD.len() + line_end))
}

/// The statement around byte `cursor` (or the one just before it).
pub fn statement_at(engine: Engine, text: &str, cursor: usize) -> Option<Range<usize>> {
    let all = split_statements(engine, text);
    all.iter()
        .find(|r| r.start <= cursor && cursor <= r.end)
        .or_else(|| all.iter().rev().find(|r| r.end <= cursor))
        .or_else(|| all.first())
        .cloned()
}

fn skip_quoted(engine: Engine, b: &[u8], start: usize) -> usize {
    let q = b[start];
    let mut i = start + 1;
    while i < b.len() {
        if b[i] == b'\\' && engine == Engine::MySql && q != b'`' {
            i += 2;
            continue;
        }
        if b[i] == q {
            if b.get(i + 1) == Some(&q) {
                i += 2;
                continue;
            }
            return i + 1;
        }
        i += 1;
    }
    b.len()
}

fn skip_line(b: &[u8], start: usize) -> usize {
    let mut i = start;
    while i < b.len() && b[i] != b'\n' {
        i += 1;
    }
    i
}

/// `$tag$ … $tag$` (tag may be empty). A lone `$1` parameter is not a quote.
fn skip_dollar(text: &str, start: usize) -> usize {
    let rest = &text[start + 1..];
    let tag_len = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    let tag = &rest[..tag_len];
    if rest.as_bytes().get(tag_len) != Some(&b'$') || tag.starts_with(|c: char| c.is_ascii_digit())
    {
        return start + 1;
    }
    let open = format!("${tag}$");
    let body = start + open.len();
    match text[body..].find(&open) {
        Some(p) => body + p + open.len(),
        None => text.len(),
    }
}

/// Text without comments and with string / identifier contents blanked, so
/// keyword checks do not look inside them.
fn strip_comments(engine: Engine, sql: &str) -> String {
    let b = sql.as_bytes();
    let mut out = String::with_capacity(sql.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\'' | b'"' | b'`' => {
                let end = skip_quoted(engine, b, i);
                out.push_str(" '' ");
                i = end;
            }
            b'-' if b.get(i + 1) == Some(&b'-') => i = skip_line(b, i),
            b'#' if engine == Engine::MySql => i = skip_line(b, i),
            b'/' if b.get(i + 1) == Some(&b'*') => {
                let end = match sql[i + 2..].find("*/") {
                    Some(p) => i + 2 + p,
                    None => b.len(),
                };
                out.push(' ');
                if engine == Engine::MySql && executable_comment(&b[i..]) {
                    // `/*!40101 SET … */`: the version number is not SQL.
                    let inner = sql[i + 2..end].trim_start_matches(['M', '!']);
                    let inner = inner.trim_start_matches(|c: char| c.is_ascii_digit());
                    out.push_str(&strip_comments(engine, inner));
                    out.push(' ');
                }
                i = (end + 2).min(b.len());
            }
            b'$' if engine == Engine::Postgres => {
                let end = skip_dollar(sql, i);
                if end > i + 1 {
                    out.push_str(" '' ");
                } else {
                    out.push('$');
                }
                i = end;
            }
            _ => {
                let ch = sql[i..].chars().next().unwrap_or(' ');
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }
    out
}

/// Upper-case words outside strings and comments.
pub fn words(engine: Engine, sql: &str) -> Vec<String> {
    strip_comments(engine, sql)
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .map(|w| w.to_ascii_uppercase())
        .collect()
}

/// First keyword of a statement (`SELECT`, `UPDATE`…), upper case.
pub fn first_keyword(engine: Engine, sql: &str) -> String {
    words(engine, sql).into_iter().next().unwrap_or_default()
}

/// Why a statement needs a confirmation before it runs, or `None`.
pub fn danger(engine: Engine, sql: &str) -> Option<String> {
    let w = words(engine, sql);
    let first = w.first().map(String::as_str).unwrap_or("");
    let has = |k: &str| w.iter().any(|x| x == k);
    match first {
        "DROP" => Some(format!(
            "DROP {}",
            w.get(1).map(String::as_str).unwrap_or("")
        )),
        "TRUNCATE" => Some("TRUNCATE".into()),
        "DELETE" if !has("WHERE") => Some("DELETE without WHERE (every row)".into()),
        "UPDATE" if !has("WHERE") => Some("UPDATE without WHERE (every row)".into()),
        "ALTER" if has("DROP") => Some("ALTER … DROP".into()),
        _ => None,
    }
}

/// Statements allowed while the connection is switched to Read-only.
pub fn is_read_only(engine: Engine, sql: &str) -> bool {
    matches!(
        first_keyword(engine, sql).as_str(),
        "SELECT" | "SHOW" | "DESCRIBE" | "DESC" | "EXPLAIN" | "WITH" | "VALUES" | "TABLE" | "USE"
    )
}

/// Sort for the Data tab: column and descending.
pub type Sort = Option<(String, bool)>;

/// One filter box under a Data grid header (#138): (column, what was typed).
pub type ColFilter = (String, String);

/// The column as text, for contains / equal / text comparisons.
fn as_text(engine: Engine, col: &str) -> String {
    let q = quote_ident(engine, col);
    match engine {
        Engine::MySql => format!("CAST({q} AS CHAR)"),
        Engine::Postgres => format!("CAST({q} AS TEXT)"),
    }
}

/// The condition of one filter box, with the Senar / wtbapp rules
/// (`y_filter_match`, `L_database::filter_parse`): text = contains (any
/// case), `=x` equal, `>x` / `<x` greater / less (numbers by value, else as
/// text), `!x` not equal, `NULL` empty, `!NULL` has a value. Values are
/// quoted string literals (LIKE wildcards escaped) or checked numbers,
/// never pasted as SQL. `None` for an empty box.
pub fn filter_condition(engine: Engine, col: &str, crit: &str) -> Option<String> {
    let crit = crit.trim();
    if crit.is_empty() {
        return None;
    }
    let q = quote_ident(engine, col);
    let txt = as_text(engine, col);
    let lit = |v: &str| quote_str(engine, v);
    let lower = crit.to_lowercase();
    if lower == "null" {
        return Some(format!("({q} IS NULL OR {txt} = '')"));
    }
    if lower == "!null" {
        return Some(format!("({q} IS NOT NULL AND {txt} <> '')"));
    }
    let (op, v) = crit.split_at(crit.chars().next().map_or(0, char::len_utf8));
    let v = v.trim();
    Some(match op {
        "=" => format!("{txt} = {}", lit(v)),
        "!" => format!("({q} IS NULL OR {txt} <> {})", lit(v)),
        ">" | "<" => match v.parse::<f64>() {
            Ok(n) if n.is_finite() => format!("{q} {op} {n}"),
            _ => format!("{txt} {op} {}", lit(v)),
        },
        _ => {
            let pat = format!(
                "%{}%",
                crit.replace('\\', "\\\\")
                    .replace('%', "\\%")
                    .replace('_', "\\_")
            );
            match engine {
                Engine::MySql => format!("LOWER({txt}) LIKE LOWER({})", lit(&pat)),
                Engine::Postgres => format!("{txt} ILIKE {}", lit(&pat)),
            }
        }
    })
}

/// The WHERE of the Data grid: the custom SQL condition (as typed, as in
/// HeidiSQL) AND every filter box. Empty when there is nothing.
pub fn data_where(engine: Engine, filter: &str, cols: &[ColFilter]) -> String {
    let mut parts: Vec<String> = Vec::new();
    let f = filter.trim().trim_end_matches(';').trim();
    if !f.is_empty() {
        parts.push(format!("({f})"));
    }
    parts.extend(
        cols.iter()
            .filter_map(|(c, v)| filter_condition(engine, c, v)),
    );
    if parts.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", parts.join(" AND "))
    }
}

/// `SELECT COUNT(*)` with the Data grid's filters (#138: "of N").
pub fn count_rows(engine: Engine, t: &TableRef, filter: &str, cols: &[ColFilter]) -> String {
    format!(
        "SELECT COUNT(*) FROM {}{}",
        table_path(engine, t),
        data_where(engine, filter, cols)
    )
}

/// `SELECT * FROM t [WHERE …] [ORDER BY …] LIMIT n OFFSET m`. `filter` is the
/// user's own SQL condition, as in HeidiSQL; `cols` the filter boxes.
pub fn select_page(
    engine: Engine,
    t: &TableRef,
    filter: &str,
    cols: &[ColFilter],
    sort: &Sort,
    offset: u64,
    limit: u64,
) -> String {
    let mut s = format!("SELECT * FROM {}", table_path(engine, t));
    s.push_str(&data_where(engine, filter, cols));
    if let Some((col, desc)) = sort {
        s.push_str(&format!(
            " ORDER BY {} {}",
            quote_ident(engine, col),
            if *desc { "DESC" } else { "ASC" }
        ));
    }
    s.push_str(&format!(" LIMIT {limit} OFFSET {offset}"));
    s
}

/// Placeholder for parameter `n` (1-based) of `col`; PostgreSQL casts text to
/// the column type so every value can be sent as text.
fn param(engine: Engine, n: usize, col: Option<&Column>) -> String {
    match engine {
        Engine::MySql => "?".into(),
        Engine::Postgres => match col.map(|c| c.full_type.trim()).filter(|t| !t.is_empty()) {
            Some(ty) => format!("CAST(${n}::text AS {ty})"),
            None => format!("${n}"),
        },
    }
}

fn find<'a>(columns: &'a [Column], name: &str) -> Option<&'a Column> {
    columns.iter().find(|c| c.name == name)
}

fn key_where(
    engine: Engine,
    columns: &[Column],
    key: &[(String, Option<String>)],
    params: &mut Vec<Option<String>>,
) -> String {
    key.iter()
        .map(|(c, v)| match v {
            None => format!("{} IS NULL", quote_ident(engine, c)),
            Some(v) => {
                params.push(Some(v.clone()));
                format!(
                    "{} = {}",
                    quote_ident(engine, c),
                    param(engine, params.len(), find(columns, c))
                )
            }
        })
        .collect::<Vec<_>>()
        .join(" AND ")
}

/// `UPDATE t SET … WHERE <key>`; one row (the caller checks the row count).
pub fn update_row(
    engine: Engine,
    t: &TableRef,
    columns: &[Column],
    key: &[(String, Option<String>)],
    set: &[(String, Option<String>)],
) -> Statement {
    let mut params = Vec::new();
    let sets = set
        .iter()
        .map(|(c, v)| {
            params.push(v.clone());
            format!(
                "{} = {}",
                quote_ident(engine, c),
                param(engine, params.len(), find(columns, c))
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let w = key_where(engine, columns, key, &mut params);
    let mut sql = format!("UPDATE {} SET {sets} WHERE {w}", table_path(engine, t));
    if engine == Engine::MySql {
        sql.push_str(" LIMIT 1");
    }
    Statement { sql, params }
}

/// `INSERT INTO t (…) VALUES (…)`; columns left out get their default.
pub fn insert_row(
    engine: Engine,
    t: &TableRef,
    columns: &[Column],
    values: &[(String, Option<String>)],
) -> Statement {
    let path = table_path(engine, t);
    if values.is_empty() {
        let sql = match engine {
            Engine::MySql => format!("INSERT INTO {path} () VALUES ()"),
            Engine::Postgres => format!("INSERT INTO {path} DEFAULT VALUES"),
        };
        return Statement {
            sql,
            params: vec![],
        };
    }
    let mut params = Vec::new();
    let names: Vec<String> = values.iter().map(|(c, _)| quote_ident(engine, c)).collect();
    let marks: Vec<String> = values
        .iter()
        .map(|(c, v)| {
            params.push(v.clone());
            param(engine, params.len(), find(columns, c))
        })
        .collect();
    Statement {
        sql: format!(
            "INSERT INTO {path} ({}) VALUES ({})",
            names.join(", "),
            marks.join(", ")
        ),
        params,
    }
}

/// `DELETE FROM t WHERE <key>`; one row.
pub fn delete_row(
    engine: Engine,
    t: &TableRef,
    columns: &[Column],
    key: &[(String, Option<String>)],
) -> Statement {
    let mut params = Vec::new();
    let w = key_where(engine, columns, key, &mut params);
    let mut sql = format!("DELETE FROM {} WHERE {w}", table_path(engine, t));
    if engine == Engine::MySql {
        sql.push_str(" LIMIT 1");
    }
    Statement { sql, params }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MY: Engine = Engine::MySql;
    const PG: Engine = Engine::Postgres;

    fn t(db: &str, schema: &str, table: &str) -> TableRef {
        TableRef {
            database: db.into(),
            schema: schema.into(),
            table: table.into(),
        }
    }

    #[test]
    fn quotes_hostile_names_and_values() {
        assert_eq!(quote_ident(MY, "a`b; DROP"), "`a``b; DROP`");
        assert_eq!(quote_ident(PG, "a\"b"), "\"a\"\"b\"");
        assert_eq!(quote_str(MY, "it's \\ ok"), "'it''s \\\\ ok'");
        assert_eq!(quote_str(PG, "it's"), "'it''s'");
        assert_eq!(quote_str(PG, "a\\b"), "E'a\\\\b'");
        assert_eq!(
            table_path(MY, &t("shop", "", "or`ders")),
            "`shop`.`or``ders`"
        );
        assert_eq!(
            table_path(PG, &t("shop", "public", "orders")),
            "\"public\".\"orders\""
        );
    }

    fn pieces(engine: Engine, s: &str) -> Vec<String> {
        split_statements(engine, s)
            .into_iter()
            .map(|r| s[r].to_string())
            .collect()
    }

    #[test]
    fn splits_scripts_respecting_quotes_and_comments() {
        assert_eq!(
            pieces(
                MY,
                "SELECT 1; select ';' -- a;b\n; # x;y\nSELECT `a;b` ;  ;"
            ),
            vec![
                "SELECT 1",
                "select ';' -- a;b",
                "# x;y
SELECT `a;b`"
            ]
        );
        assert_eq!(
            pieces(MY, "INSERT INTO t VALUES ('it\\'s; x'); SELECT 2"),
            vec!["INSERT INTO t VALUES ('it\\'s; x')", "SELECT 2"]
        );
        assert_eq!(
            pieces(
                PG,
                "CREATE FUNCTION f() RETURNS int AS $$ SELECT 1; $$ LANGUAGE sql; SELECT $1; /* ; */ SELECT 'a''b;'"
            ),
            vec![
                "CREATE FUNCTION f() RETURNS int AS $$ SELECT 1; $$ LANGUAGE sql",
                "SELECT $1",
                "/* ; */ SELECT 'a''b;'"
            ]
        );
        assert!(pieces(PG, "  -- only a comment\n ; ").is_empty());
    }

    /// HeidiSQL / mysqldump routine dumps (#243), made-up names.
    const DUMP: &str = "-- Dumping structure for procedure shop.update_user_role
DELIMITER //
CREATE PROCEDURE `update_user_role`(IN `p_user_id` INT(10), IN `p_role_id` INT(10))
    NO SQL
BEGIN
    DECLARE v_id INT(10);
    SELECT id INTO v_id FROM user_role WHERE user_id = p_user_id LIMIT 1;
    IF v_id IS NULL THEN
        INSERT INTO user_role (user_id, role_id) VALUES (p_user_id, ';//');
    END IF;
END//
DELIMITER ;
SELECT 1;
";

    #[test]
    fn delimiter_command_changes_the_terminator() {
        let p = pieces(MY, DUMP);
        assert_eq!(p.len(), 2, "{p:?}");
        assert!(p[0].starts_with("CREATE PROCEDURE `update_user_role`"));
        assert!(p[0].ends_with("    END IF;\nEND"));
        assert!(p[0].contains("VALUES (p_user_id, ';//');"));
        assert_eq!(p[1], "SELECT 1");
        assert!(
            p.iter()
                .all(|s| !s.to_ascii_uppercase().contains("DELIMITER"))
        );

        // `$$`, lower case, several routines, plain statements between them,
        // text after the last terminator.
        let s = "delimiter $$\nDROP PROCEDURE IF EXISTS a$$\nCREATE PROCEDURE a() BEGIN SELECT 1; SELECT 2; END$$\n\
                 CREATE TRIGGER t BEFORE INSERT ON x FOR EACH ROW BEGIN SET NEW.a = 1; END $$\n\
                 DELIMITER ;;\nCREATE EVENT e ON SCHEDULE EVERY 1 DAY DO BEGIN DELETE FROM x WHERE a = 1; END;;\n\
                 delimiter ;\nSELECT 2; SELECT 3";
        assert_eq!(
            pieces(MY, s),
            vec![
                "DROP PROCEDURE IF EXISTS a",
                "CREATE PROCEDURE a() BEGIN SELECT 1; SELECT 2; END",
                "CREATE TRIGGER t BEFORE INSERT ON x FOR EACH ROW BEGIN SET NEW.a = 1; END",
                "CREATE EVENT e ON SCHEDULE EVERY 1 DAY DO BEGIN DELETE FROM x WHERE a = 1; END",
                "SELECT 2",
                "SELECT 3"
            ]
        );
        assert_eq!(danger(MY, &pieces(MY, s)[0]), Some("DROP PROCEDURE".into()));
        assert!(!is_read_only(MY, &pieces(MY, s)[1]));
    }

    #[test]
    fn delimiter_only_counts_as_a_command() {
        // In strings, identifiers, comments and inside a statement it is text.
        let s = "SELECT 'DELIMITER //'; /* DELIMITER // */ SELECT `delimiter` FROM t;\n\
                 -- DELIMITER //\n# DELIMITER //\nUPDATE t SET\n  delimiter = 'x' WHERE id = 1;\nSELECT 4";
        assert_eq!(
            pieces(MY, s),
            vec![
                "SELECT 'DELIMITER //'",
                "/* DELIMITER // */ SELECT `delimiter` FROM t",
                "-- DELIMITER //\n# DELIMITER //\nUPDATE t SET\n  delimiter = 'x' WHERE id = 1",
                "SELECT 4"
            ]
        );
        // Without a token, or as part of a longer word, nothing changes.
        assert_eq!(
            pieces(MY, "DELIMITER\nSELECT 1; x"),
            vec!["DELIMITER\nSELECT 1", "x"]
        );
        assert_eq!(pieces(MY, "delimiters // ; x"), vec!["delimiters //", "x"]);
        // PostgreSQL has no such command.
        assert_eq!(
            pieces(PG, "DELIMITER //\nSELECT 1; SELECT 2"),
            vec!["DELIMITER //\nSELECT 1", "SELECT 2"]
        );
        // Multi-byte text next to a multi-byte terminator.
        assert_eq!(
            pieces(MY, "DELIMITER §§\nSELECT 'é;'§§ SELECT 2 §§"),
            vec!["SELECT 'é;'", "SELECT 2"]
        );
    }

    #[test]
    fn mysql_executable_comments_are_statements() {
        let s = "/*!40101 SET NAMES utf8mb4 */;\n/* plain */;\n/*M!100616 SET NOTE_VERBOSITY=0 */;\n\
                 DELIMITER ;;\n/*!50003 CREATE*/ /*!50003 TRIGGER t BEFORE INSERT ON x FOR EACH ROW BEGIN SET NEW.a = 1; END */;;\n\
                 DELIMITER ;\nSELECT 1";
        let p = pieces(MY, s);
        assert_eq!(p.len(), 4, "{p:?}");
        assert_eq!(p[0], "/*!40101 SET NAMES utf8mb4 */");
        assert_eq!(first_keyword(MY, &p[0]), "SET");
        assert_eq!(first_keyword(MY, &p[1]), "SET");
        assert!(p[2].ends_with("SET NEW.a = 1; END */"));
        assert_eq!(first_keyword(MY, &p[2]), "CREATE");
        // PostgreSQL: still a comment.
        assert!(pieces(PG, "/*!40101 SET x */;").is_empty());
    }

    #[test]
    fn splitter_can_skip_text_that_is_not_sql() {
        let s = "COPY t (a) FROM stdin;\nit's;data\n\\.\nSELECT 1;";
        let mut sp = Splitter::new(PG, s);
        assert_eq!(&s[sp.next().unwrap()], "COPY t (a) FROM stdin");
        let end = s.find("\\.\n").unwrap() + 3;
        sp.skip_to(end);
        assert_eq!(&s[sp.next().unwrap()], "SELECT 1");
        assert_eq!(sp.next(), None);
    }

    #[test]
    fn cursor_inside_a_routine_picks_the_whole_block() {
        let at = DUMP.find("DECLARE").unwrap();
        let r = statement_at(MY, DUMP, at).unwrap();
        assert!(DUMP[r].starts_with("CREATE PROCEDURE"));
        let at = DUMP.find("SELECT 1").unwrap() + 2;
        assert_eq!(&DUMP[statement_at(MY, DUMP, at).unwrap()], "SELECT 1");
    }

    #[test]
    fn finds_the_statement_under_the_cursor() {
        let s = "SELECT 1;\nSELECT 2;\n";
        assert_eq!(&s[statement_at(MY, s, 3).unwrap()], "SELECT 1");
        assert_eq!(&s[statement_at(MY, s, 12).unwrap()], "SELECT 2");
        assert_eq!(&s[statement_at(MY, s, s.len()).unwrap()], "SELECT 2");
        assert_eq!(statement_at(MY, "", 0), None);
    }

    #[test]
    fn flags_dangerous_statements() {
        assert_eq!(danger(MY, "drop table x").as_deref(), Some("DROP TABLE"));
        assert!(danger(MY, "TRUNCATE t").is_some());
        assert!(danger(MY, "DELETE FROM t").is_some());
        assert!(danger(MY, "delete from t where id = 1").is_none());
        assert!(
            danger(MY, "UPDATE t SET a = 'where'").is_some(),
            "WHERE in a string"
        );
        assert!(
            danger(PG, "UPDATE t SET a = 1 -- where\n").is_some(),
            "WHERE in a comment"
        );
        assert!(danger(PG, "update t set a = 1 where b").is_none());
        assert!(danger(MY, "ALTER TABLE t DROP COLUMN c").is_some());
        assert!(danger(MY, "/* drop */ SELECT 1").is_none());
        assert!(danger(MY, "SELECT * FROM t").is_none());
    }

    #[test]
    fn read_only_allows_only_reading_statements() {
        assert!(is_read_only(MY, "  select 1"));
        assert!(is_read_only(PG, "WITH x AS (SELECT 1) SELECT * FROM x"));
        assert!(is_read_only(MY, "-- c\nSHOW TABLES"));
        assert!(!is_read_only(MY, "INSERT INTO t VALUES (1)"));
        assert!(!is_read_only(PG, "SET default_transaction_read_only = off"));
        assert!(!is_read_only(MY, "CREATE TABLE x (a int)"));
    }

    #[test]
    fn page_query_with_filter_sort_and_limit() {
        assert_eq!(
            select_page(
                MY,
                &t("shop", "", "orders"),
                " id > 5 ; ",
                &[],
                &Some(("na`me".into(), true)),
                2000,
                1000
            ),
            "SELECT * FROM `shop`.`orders` WHERE (id > 5) ORDER BY `na``me` DESC LIMIT 1000 OFFSET 2000"
        );
        assert_eq!(
            select_page(PG, &t("shop", "public", "orders"), "", &[], &None, 0, 1000),
            "SELECT * FROM \"public\".\"orders\" LIMIT 1000 OFFSET 0"
        );
    }

    #[test]
    fn filter_boxes_follow_the_wtbapp_rules_and_are_quoted() {
        // #138: one box per column, values as literals, never as SQL.
        let f = |e, c: &str, v: &str| filter_condition(e, c, v).unwrap_or_default();
        assert_eq!(f(MY, "city", ""), "");
        assert_eq!(
            f(MY, "city", "spring"),
            "LOWER(CAST(`city` AS CHAR)) LIKE LOWER('%spring%')"
        );
        assert_eq!(
            f(PG, "city", "50%_off"),
            "CAST(\"city\" AS TEXT) ILIKE E'%50\\\\%\\\\_off%'"
        );
        assert_eq!(f(MY, "id", "=7"), "CAST(`id` AS CHAR) = '7'");
        assert_eq!(f(MY, "id", ">10"), "`id` > 10");
        assert_eq!(
            f(PG, "day", "<2026-11-20"),
            "CAST(\"day\" AS TEXT) < '2026-11-20'"
        );
        assert_eq!(
            f(MY, "name", "!O'Brien"),
            "(`name` IS NULL OR CAST(`name` AS CHAR) <> 'O''Brien')"
        );
        assert_eq!(
            f(MY, "note", "null"),
            "(`note` IS NULL OR CAST(`note` AS CHAR) = '')"
        );
        assert_eq!(
            f(PG, "note", "!NULL"),
            "(\"note\" IS NOT NULL AND CAST(\"note\" AS TEXT) <> '')"
        );
        // An injection attempt stays inside a string literal.
        assert_eq!(
            f(MY, "city", "x') OR 1=1 --"),
            "LOWER(CAST(`city` AS CHAR)) LIKE LOWER('%x'') OR 1=1 --%')"
        );
        let both = data_where(
            MY,
            "price > 1",
            &[
                ("city".into(), "=Springfield".into()),
                ("note".into(), " ".into()),
            ],
        );
        assert_eq!(
            both,
            " WHERE (price > 1) AND CAST(`city` AS CHAR) = 'Springfield'"
        );
        assert_eq!(
            count_rows(MY, &t("shop", "", "orders"), "", &[]),
            "SELECT COUNT(*) FROM `shop`.`orders`"
        );
    }

    fn cols() -> Vec<Column> {
        vec![
            Column {
                name: "id".into(),
                full_type: "integer".into(),
                ..Default::default()
            },
            Column {
                name: "name".into(),
                full_type: "character varying(50)".into(),
                ..Default::default()
            },
        ]
    }

    #[test]
    fn row_statements_bind_values() {
        let tbl = t("shop", "public", "or\"ders");
        let key = vec![("id".to_string(), Some("7".to_string()))];
        let set = vec![("name".to_string(), Some("Bob'; --".to_string()))];

        let u = update_row(MY, &tbl, &cols(), &key, &set);
        assert_eq!(
            u.sql,
            "UPDATE `shop`.`or\"ders` SET `name` = ? WHERE `id` = ? LIMIT 1"
        );
        assert_eq!(u.params, vec![Some("Bob'; --".into()), Some("7".into())]);

        let u = update_row(PG, &tbl, &cols(), &key, &[("name".into(), None)]);
        assert_eq!(
            u.sql,
            "UPDATE \"public\".\"or\"\"ders\" SET \"name\" = CAST($1::text AS character varying(50)) WHERE \"id\" = CAST($2::text AS integer)"
        );
        assert_eq!(u.params, vec![None, Some("7".into())]);

        let i = insert_row(PG, &tbl, &cols(), &set);
        assert_eq!(
            i.sql,
            "INSERT INTO \"public\".\"or\"\"ders\" (\"name\") VALUES (CAST($1::text AS character varying(50)))"
        );
        assert_eq!(
            insert_row(MY, &tbl, &cols(), &[]).sql,
            "INSERT INTO `shop`.`or\"ders` () VALUES ()"
        );
        assert_eq!(
            insert_row(PG, &tbl, &cols(), &[]).sql,
            "INSERT INTO \"public\".\"or\"\"ders\" DEFAULT VALUES"
        );

        let d = delete_row(
            MY,
            &tbl,
            &cols(),
            &[("id".into(), Some("7".into())), ("x".into(), None)],
        );
        assert_eq!(
            d.sql,
            "DELETE FROM `shop`.`or\"ders` WHERE `id` = ? AND `x` IS NULL LIMIT 1"
        );
        assert_eq!(d.params, vec![Some("7".into())]);
    }
}
