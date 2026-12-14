//! Application check profiles (#240): known-unsafe settings ("advisory
//! rules") checked in config files, the templates the application rebuilds
//! them from, and the running copy; plus the data lines the application scan
//! sends to `secread.sh`.

use serde::Deserialize;

use super::{App, RuleHit};

/// Rules shipped with Telepad.
pub const ADVISORIES: &str = include_str!("advisories.toml");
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

#[derive(Deserialize)]
struct File {
    #[serde(default)]
    rule: Vec<Rule>,
}

/// Parse a rule file; every rule is checked.
pub fn parse(text: &str, source: &str) -> Result<Vec<Rule>, String> {
    let f: File = toml::from_str(text).map_err(|e| format!("{source}: {e}"))?;
    let mut out = Vec::new();
    for mut r in f.rule {
        check(&r).map_err(|e| format!("{source}: rule {}: {e}", r.id))?;
        r.source = source.to_string();
        out.push(r);
    }
    Ok(out)
}

fn check(r: &Rule) -> Result<(), String> {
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

/// Shipped rules plus local ones (a local rule with a shipped id replaces it).
pub fn merged(local: Option<&str>) -> (Vec<Rule>, Option<String>) {
    let mut rules = parse(ADVISORIES, "shipped").unwrap_or_default();
    let mut err = None;
    if let Some(text) = local {
        match parse(text, "security_rules.toml") {
            Ok(mine) => {
                for r in mine {
                    rules.retain(|x| x.id != r.id);
                    rules.push(r);
                }
            }
            Err(e) => err = Some(e),
        }
    }
    (rules, err)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shipped_rules_parse_and_validate() {
        let r = parse(ADVISORIES, "shipped").unwrap();
        assert!(r.len() >= 8);
        let mut ids: Vec<&str> = r.iter().map(|x| x.id.as_str()).collect();
        ids.sort_unstable();
        let n = ids.len();
        ids.dedup();
        assert_eq!(n, ids.len(), "ids are unique");
        assert!(r.iter().all(|x| x.reference.starts_with("https://")));
    }

    #[test]
    fn bad_local_rules_are_reported_and_shipped_kept() {
        let (rules, err) = merged(Some(
            "[[rule]]\nid = \"x y\"\nprofile = \"php\"\ntitle = \"t\"\nfile = \"/etc/x\"\nunsafe = \"u\"\nreference = \"r\"\n",
        ));
        assert!(err.unwrap().contains("id"));
        assert!(!rules.is_empty());
        let local = "[[rule]]\nid = \"app-monitor\"\nprofile = \"mailsuite\"\ntitle = \"Monitor runs captured text\"\nseverity = \"fail\"\nfile = \"/opt/*/conf/monitor.conf\"\ntemplate = \"/opt/*/conf/monitor.conf.in\"\nrunning = \"/opt/*/data/tmp/.monitor.*\"\nunsafe = \"(.*)\"\nsafe = \"([A-Za-z0-9_.-]+)\"\nreference = \"https://example.com/advisory\"\n";
        let (rules, err) = merged(Some(local));
        assert!(err.is_none(), "{err:?}");
        assert!(
            rules
                .iter()
                .any(|r| r.id == "app-monitor" && r.source == "security_rules.toml")
        );
    }

    #[test]
    fn rules_apply_by_profile_version_and_switch() {
        let mut r = parse(ADVISORIES, "shipped").unwrap().remove(0);
        let php = vec![App {
            profile: "php".into(),
            version: "8.2.12".into(),
            detail: String::new(),
        }];
        assert!(applies(&r, &php, &[]));
        assert!(!applies(&r, &php, &["php".into()]));
        assert!(!applies(&r, &[], &[]));
        r.max_version = Some("8.2".into());
        assert!(!applies(&r, &php, &[]));
        r.max_version = Some("8.10".into());
        assert!(applies(&r, &php, &[]));
    }

    #[test]
    fn data_lines_and_outcomes() {
        let local = "[[rule]]\nid = \"mon\"\nprofile = \"mailsuite\"\ntitle = \"Monitor\"\nfile = \"/opt/*/conf/m.conf\"\ntemplate = \"/opt/*/conf/m.conf.in\"\nrunning = \"/opt/*/tmp/.m.*\"\nunsafe = \"(.*)\"\nreference = \"https://example.com\"\n";
        let rules = parse(local, "l").unwrap();
        let apps = vec![App {
            profile: "mailsuite".into(),
            ..Default::default()
        }];
        let lines = data_lines(&rules, &apps, &[]);
        assert_eq!(lines.len(), 3);
        assert!(lines[0].starts_with(&format!("R{US}mon#file{US}/opt/*/conf/m.conf{US}(.*)")));
        let hit = |role: &str, file: &str, u: bool| RuleHit {
            rule: format!("mon#{role}"),
            file: file.into(),
            unsafe_found: u,
            safe_found: false,
            noaccess: false,
        };
        // Fixed in the file, still in the template and the running copy.
        let o = outcomes(
            &rules,
            &[
                hit("file", "/opt/a/conf/m.conf", false),
                hit("template", "/opt/a/conf/m.conf.in", true),
                hit("running", "/opt/a/tmp/.m.1", true),
            ],
            &apps,
            &[],
        );
        assert_eq!(o.len(), 2);
        assert!(matches!(o[0].1, Outcome::RunningOnly(_)));
        assert!(matches!(o[1].1, Outcome::Template(_)));
        let o = outcomes(
            &rules,
            &[hit("file", "/opt/a/conf/m.conf", true)],
            &apps,
            &[],
        );
        assert_eq!(
            o,
            vec![(&rules[0], Outcome::Active("/opt/a/conf/m.conf".into()))]
        );
    }
}
