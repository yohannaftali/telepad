//! Application check profiles (#240): known-unsafe settings ("advisory
//! rules") checked in config files, the templates the application rebuilds
//! them from, and the running copy; plus the data lines the application scan
//! sends to `secread.sh`.

pub use telepad_domain::security::profiles::*;

use serde::Deserialize;

/// Rules shipped with Telepad.
pub const ADVISORIES: &str = include_str!("advisories.toml");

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::security::App;
    use crate::security::RuleHit;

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
}
