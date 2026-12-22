//! Application rules (#240): which apply to a host and what they found. The
//! rule files are read by `telepad_core::security::profiles`.

use serde::Deserialize;

use super::{App, RuleHit};
/// Separator of rule data lines (regular expressions may hold `|`).
pub const US: char = '\u{1f}';

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Rule {
    pub id: String,
    pub profile: String,
    pub title: String,
    #[serde(default = "warn")]
    pub severity: String,
    pub file: String,
    #[serde(default)]
    pub template: Option<String>,
    #[serde(default)]
    pub running: Option<String>,
    #[serde(rename = "unsafe")]
    pub unsafe_text: String,
    #[serde(default)]
    pub safe: Option<String>,
    #[serde(default)]
    pub regex: bool,
    #[serde(default)]
    pub min_version: Option<String>,
    #[serde(default)]
    pub max_version: Option<String>,
    pub reference: String,
    /// Where it came from (`shipped` or the local file); not in the file.
    #[serde(skip)]
    pub source: String,
}

fn warn() -> String {
    "warn".into()
}

pub fn check(r: &Rule) -> Result<(), String> {
    if r.id.is_empty()
        || !r
            .id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("id: letters, digits, - and _".into());
    }
    if !["fail", "warn"].contains(&r.severity.as_str()) {
        return Err("severity: fail or warn".into());
    }
    for g in [Some(&r.file), r.template.as_ref(), r.running.as_ref()]
        .into_iter()
        .flatten()
    {
        if !g.starts_with('/') || g.contains(char::is_whitespace) || g.contains("..") {
            return Err(format!("{g}: an absolute path without spaces or .."));
        }
    }
    for t in [
        Some(&r.unsafe_text),
        r.safe.as_ref(),
        Some(&r.title),
        Some(&r.reference),
    ]
    .into_iter()
    .flatten()
    {
        if t.contains(['\n', '\r', US, '\0']) {
            return Err("one line each".into());
        }
    }
    if r.unsafe_text.is_empty() {
        return Err("unsafe is empty".into());
    }
    if r.regex {
        regex::Regex::new(&r.unsafe_text.replace("[[:space:]]", r"\s"))
            .map_err(|e| format!("unsafe is not a regular expression: {e}"))?;
    }
    Ok(())
}

/// Dotted numeric compare: 8.1.2 < 8.10.
fn version_lt(a: &str, b: &str) -> bool {
    let n = |s: &str| -> Vec<u64> {
        s.split(|c: char| !c.is_ascii_digit())
            .filter(|x| !x.is_empty())
            .map(|x| x.parse().unwrap_or(0))
            .collect()
    };
    n(a) < n(b)
}

/// A rule applies on a host when its profile was detected, is not turned
/// off, and the detected version is in range (unknown version: applies).
pub fn applies(r: &Rule, apps: &[App], off: &[String]) -> bool {
    if off.contains(&r.profile) {
        return false;
    }
    apps.iter().filter(|a| a.profile == r.profile).any(|a| {
        let v = a.version.trim();
        if v.is_empty() {
            return true;
        }
        r.min_version.as_deref().is_none_or(|m| !version_lt(v, m))
            && r.max_version.as_deref().is_none_or(|m| version_lt(v, m))
    })
}

/// Data lines for `secread.sh appscan`: one per rule and role
/// (`<id>#file`, `#template`, `#running`).
pub fn data_lines(rules: &[Rule], apps: &[App], off: &[String]) -> Vec<String> {
    let mut v = Vec::new();
    for r in rules.iter().filter(|r| applies(r, apps, off)) {
        for (role, g) in [
            ("file", Some(&r.file)),
            ("template", r.template.as_ref()),
            ("running", r.running.as_ref()),
        ] {
            let Some(g) = g else { continue };
            v.push(
                [
                    "R",
                    &format!("{}#{role}", r.id),
                    g,
                    &r.unsafe_text,
                    r.safe.as_deref().unwrap_or(""),
                    if r.regex { "1" } else { "0" },
                ]
                .join(&US.to_string()),
            );
        }
    }
    v
}

/// What a rule's hits mean.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The unsafe setting is in the config file.
    Active(String),
    /// Fixed in the config file, still in the running copy.
    RunningOnly(String),
    /// Fixed in the config file, but the template still has it.
    Template(String),
}

/// Outcomes per rule from the scan's hits.
pub fn outcomes<'a>(
    rules: &'a [Rule],
    hits: &[RuleHit],
    apps: &[App],
    off: &[String],
) -> Vec<(&'a Rule, Outcome)> {
    let mut out = Vec::new();
    for r in rules.iter().filter(|r| applies(r, apps, off)) {
        let role = |role: &str| -> Vec<&RuleHit> {
            hits.iter()
                .filter(|h| h.rule == format!("{}#{role}", r.id) && h.unsafe_found && !h.safe_found)
                .collect()
        };
        let active = role("file");
        for h in &active {
            out.push((r, Outcome::Active(h.file.clone())));
        }
        if active.is_empty() {
            for h in role("running") {
                out.push((r, Outcome::RunningOnly(h.file.clone())));
            }
            for h in role("template") {
                out.push((r, Outcome::Template(h.file.clone())));
            }
        }
    }
    out
}
