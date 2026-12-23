//! Entries of the history (#100): kinds, outcomes, masked passwords and the
//! CSV export. The database is `telepad_core::history`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Transfer,
    FileOp,
    Sql,
    /// A stack / container action or stack update through Portainer (#173).
    Portainer,
    /// A security approval, accept mark or hunt (#235-#240).
    Security,
    /// A change of this computer from My Computer (#332).
    Computer,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Transfer => "transfer",
            Kind::FileOp => "fileop",
            Kind::Sql => "sql",
            Kind::Portainer => "portainer",
            Kind::Security => "security",
            Kind::Computer => "computer",
        }
    }
    pub fn parse(s: &str) -> Kind {
        match s {
            "fileop" => Kind::FileOp,
            "sql" => Kind::Sql,
            "portainer" => Kind::Portainer,
            "security" => Kind::Security,
            "computer" => Kind::Computer,
            _ => Kind::Transfer,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    #[serde(rename = "done")]
    #[default]
    Done,
    Failed,
    Cancelled,
    /// Database: the transaction was rolled back.
    #[serde(rename = "rolled back")]
    RolledBack,
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Outcome::Done => "done",
            Outcome::Failed => "failed",
            Outcome::Cancelled => "cancelled",
            Outcome::RolledBack => "rolled back",
        }
    }
    pub fn parse(s: &str) -> Outcome {
        match s {
            "failed" => Outcome::Failed,
            "cancelled" => Outcome::Cancelled,
            "rolled back" => Outcome::RolledBack,
            _ => Outcome::Done,
        }
    }
}

/// One thing Telepad did (JSON in a Config page export, #226).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    /// Unix seconds; `None` until written (the runtime stamps it).
    pub at: Option<i64>,
    pub kind: Kind,
    /// Host alias.
    pub host: String,
    /// Database connection (`DbTarget::key`); empty for files.
    pub target: String,
    /// One line: "Upload 3 items → /srv/www", "UPDATE `shop`.`items`".
    pub title: String,
    /// Paths (one per line) or the SQL as it ran.
    pub detail: String,
    pub outcome: Outcome,
    /// Error text, or what was skipped.
    pub error: String,
    /// Database: rows affected.
    pub rows: Option<u64>,
    pub bytes: Option<u64>,
    pub files: Option<u64>,
    pub duration_ms: Option<u64>,
    /// SFTP, scp -O, rsync, rsync (dry run); database: engine.
    pub method: String,
    /// Database user.
    pub user: String,
    /// Database / schema.
    pub database: String,
}

/// Which entries a window shows.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Scope {
    /// A host's transfers and file operations.
    Files(String),
    /// A database connection's statements.
    Db(String),
}

/// Literals after `IDENTIFIED BY`, `PASSWORD` (also `PASSWORD(...)`) and
/// `IDENTIFIED WITH … BY` replaced by `'***'`, so a `CREATE USER` / `ALTER
/// USER` / `SET PASSWORD` never keeps its password in the history.
pub fn mask_secrets(sql: &str) -> String {
    let lower = sql.to_ascii_lowercase();
    let mut out = String::with_capacity(sql.len());
    let mut i = 0;
    let bytes = sql.as_bytes();
    while i < sql.len() {
        let rest = &lower[i..];
        let key = ["identified by", "password"]
            .iter()
            .find(|k| rest.starts_with(**k) && word_start(&lower, i))
            .map(|k| k.len());
        if let Some(n) = key {
            out.push_str(&sql[i..i + n]);
            i += n;
            // Spaces, `=`, `(` before the literal.
            while i < sql.len() && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r' | b'=' | b'(') {
                out.push(bytes[i] as char);
                i += 1;
            }
            if i < sql.len() && matches!(bytes[i], b'\'' | b'"') {
                let q = bytes[i];
                let mut j = i + 1;
                while j < sql.len() {
                    if bytes[j] == b'\\' {
                        j += 2;
                        continue;
                    }
                    if bytes[j] == q {
                        if j + 1 < sql.len() && bytes[j + 1] == q {
                            j += 2;
                            continue;
                        }
                        break;
                    }
                    j += 1;
                }
                out.push_str("'***'");
                i = (j + 1).min(sql.len());
            }
            continue;
        }
        let ch = sql[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn word_start(s: &str, i: usize) -> bool {
    i == 0
        || !s[..i]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `YYYY-MM-DD HH:MM:SS` in UTC for unix seconds.
pub fn format_utc(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Civil from days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// Entries as CSV (header line, RFC 4180 quoting), for Export.
/// Text cells that a spreadsheet would read as a formula (#111) get a
/// leading `'`: file names and error text come from hosts, SQL from users.
fn defuse(s: &str) -> std::borrow::Cow<'_, str> {
    if s.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{s}").into()
    } else {
        s.into()
    }
}

pub fn to_csv(entries: &[Entry]) -> String {
    let q = |s: &str| {
        if s.contains([',', '"', '\n', '\r']) {
            format!("\"{}\"", s.replace('"', "\"\""))
        } else {
            s.to_string()
        }
    };
    let t = |s: &str| q(&defuse(s));
    let n = |v: Option<u64>| v.map(|v| v.to_string()).unwrap_or_default();
    let mut out = String::from(
        "time_utc,kind,host,target,title,detail,outcome,error,rows,bytes,files,duration_ms,method,user,database\n",
    );
    for e in entries {
        // Times, kinds, outcomes and numbers are Telepad's own; the rest is text.
        let fields = [
            q(&e.at.map(format_utc).unwrap_or_default()),
            q(e.kind.as_str()),
            t(&e.host),
            t(&e.target),
            t(&e.title),
            t(&e.detail),
            q(e.outcome.as_str()),
            t(&e.error),
            q(&n(e.rows)),
            q(&n(e.bytes)),
            q(&n(e.files)),
            q(&n(e.duration_ms)),
            t(&e.method),
            t(&e.user),
            t(&e.database),
        ];
        out.push_str(&fields.join(","));
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn transfer(host: &str, title: &str) -> Entry {
        Entry {
            kind: Kind::Transfer,
            host: host.into(),
            title: title.into(),
            detail: "/home/me/a.txt\n→ /srv/www".into(),
            bytes: Some(10),
            files: Some(1),
            method: "SFTP".into(),
            ..Default::default()
        }
    }

    #[test]
    fn passwords_in_sql_are_masked() {
        assert_eq!(
            mask_secrets("CREATE USER 'a'@'%' IDENTIFIED BY 's3cr,et';"),
            "CREATE USER 'a'@'%' IDENTIFIED BY '***';"
        );
        assert_eq!(
            mask_secrets("ALTER ROLE app WITH PASSWORD 'x''y' VALID UNTIL 'infinity'"),
            "ALTER ROLE app WITH PASSWORD '***' VALID UNTIL 'infinity'"
        );
        assert_eq!(
            mask_secrets("SET PASSWORD FOR bob = PASSWORD('pw')"),
            "SET PASSWORD FOR bob = PASSWORD('***')"
        );
        assert_eq!(
            mask_secrets("UPDATE users SET password_hash = 'abc'"),
            "UPDATE users SET password_hash = 'abc'",
            "only the keyword itself"
        );
        assert_eq!(mask_secrets("SELECT 'é' -- ü"), "SELECT 'é' -- ü");
    }

    #[test]
    fn csv_cells_that_look_like_formulas_are_defused() {
        let csv = to_csv(&[Entry {
            at: Some(0),
            title: "=HYPERLINK(\"http://example.invalid\",\"x\")".into(),
            detail: "-- cleanup\nDELETE FROM t".into(),
            error: "@SUM(1)".into(),
            user: "+ops".into(),
            rows: Some(3),
            ..Default::default()
        }]);
        let row = csv.lines().nth(1).unwrap();
        assert!(
            row.contains("\"'=HYPERLINK(\"\"http://example.invalid\"\""),
            "{row}"
        );
        assert!(csv.contains("\"'-- cleanup"), "{csv}");
        assert!(csv.contains(",'@SUM(1),"), "{csv}");
        assert!(csv.contains(",'+ops,"), "{csv}");
        assert!(csv.contains(",3,"), "numbers unchanged: {csv}");
        assert!(row.starts_with("1970-01-01 00:00:00,"), "times unchanged");
    }

    #[test]
    fn utc_times_and_csv() {
        assert_eq!(format_utc(0), "1970-01-01 00:00:00");
        assert_eq!(format_utc(1_795_000_000), "2026-11-18 11:06:40");
        let csv = to_csv(&[Entry {
            at: Some(0),
            title: "a, \"b\"".into(),
            ..transfer("web1", "")
        }]);
        assert!(csv.starts_with("time_utc,kind,"));
        assert!(csv.contains("\"a, \"\"b\"\"\""));
        assert!(csv.contains("\"/home/me/a.txt\n→ /srv/www\""));
    }
}
