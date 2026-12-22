//! Indicators of compromise (#238): one central list, validated per kind,
//! imported / exported as CSV, plain text or STIX 2.1 indicators, matched
//! against live facts and searched for on hosts by a read-only Hunt.

pub use telepad_domain::security::ioc::*;

use sha2::{Digest, Sha256};

/// Import CSV (`kind,value,note,expires`, header optional), STIX 2.1 JSON
/// or plain text (one value per line, kind detected), by content.
pub fn import(text: &str, source: &str) -> Imported {
    let t = text.trim_start_matches('\u{feff}').trim();
    let mut out = if t.starts_with('{') {
        import_stix(t)
    } else if t.lines().next().is_some_and(|l| l.contains(',')) {
        import_csv(t)
    } else {
        import_plain(t)
    };
    for i in &mut out.iocs {
        i.source = source.to_string();
    }
    out
}

fn import_stix(t: &str) -> Imported {
    let mut out = Imported::default();
    let v: serde_json::Value = match serde_json::from_str(t) {
        Ok(v) => v,
        Err(e) => {
            out.skipped.push(format!("not JSON: {e}"));
            return out;
        }
    };
    let objects: Vec<serde_json::Value> = match v.get("objects") {
        Some(serde_json::Value::Array(a)) => a.clone(),
        _ => vec![v],
    };
    let re = regex::Regex::new(
        r#"(ipv4-addr|ipv6-addr|domain-name|file):(value|name|hashes\.'?SHA-?256'?)\s*=\s*'([^']+)'"#,
    )
    .ok();
    for o in objects
        .iter()
        .filter(|o| o.get("type").and_then(|t| t.as_str()) == Some("indicator"))
    {
        let pattern = o.get("pattern").and_then(|p| p.as_str()).unwrap_or("");
        let note = o
            .get("name")
            .or_else(|| o.get("description"))
            .and_then(|n| n.as_str())
            .unwrap_or("")
            .replace(FORBIDDEN, " ");
        let expires = o
            .get("valid_until")
            .and_then(|d| d.as_str())
            .and_then(|d| super::parse::parse_datetime(&d.replace('Z', "")));
        let mut found = false;
        for c in re.iter().flat_map(|re| re.captures_iter(pattern)) {
            let (obj, prop, val) = (&c[1], &c[2], &c[3]);
            let kind = match (obj, prop) {
                ("ipv4-addr" | "ipv6-addr", "value") => {
                    if val.contains('/') {
                        IocKind::Cidr
                    } else {
                        IocKind::Ip
                    }
                }
                ("domain-name", "value") => IocKind::Domain,
                ("file", "name") => IocKind::Name,
                ("file", _) => IocKind::Sha256,
                _ => continue,
            };
            found = true;
            match Ioc::new(kind, val) {
                Ok(mut i) => {
                    i.note = note.clone();
                    i.expires = expires;
                    out.iocs.push(i);
                }
                Err(e) => out.skipped.push(format!("{val}: {e}")),
            }
        }
        if !found {
            out.skipped
                .push(format!("pattern not supported: {pattern}"));
        }
    }
    out
}

/// STIX 2.1 bundle of indicators for the kinds STIX patterns can express
/// (addresses, networks, domains, file names, SHA-256); the others are left out.
pub fn to_stix(iocs: &[Ioc], now: i64) -> String {
    let ts = format!("{}Z", crate::history::format_utc(now).replace(' ', "T"));
    let ts = if ts.len() == 17 {
        ts.replace('Z', ":00Z")
    } else {
        ts
    };
    let mut objects = Vec::new();
    for i in iocs {
        let Some(pattern) = i.stix_pattern() else {
            continue;
        };
        let mut o = serde_json::json!({
            "type": "indicator",
            "spec_version": "2.1",
            "id": format!("indicator--{}", uuid5(&format!("{}|{}", i.kind.as_str(), i.value))),
            "created": ts,
            "modified": ts,
            "name": if i.note.is_empty() { i.value.clone() } else { i.note.clone() },
            "pattern": pattern,
            "pattern_type": "stix",
            "valid_from": ts,
        });
        if let Some(e) = i.expires {
            o["valid_until"] = serde_json::Value::String(format!(
                "{}:00Z",
                crate::history::format_utc(e).replace(' ', "T")
            ));
        }
        objects.push(o);
    }
    let b = serde_json::json!({
        "type": "bundle",
        "id": format!("bundle--{}", uuid5(&format!("telepad|{now}|{}", objects.len()))),
        "objects": objects,
    });
    serde_json::to_string_pretty(&b).unwrap_or_default()
}

/// A name-based UUID (version 5 layout over SHA-256) so exports are stable.
fn uuid5(name: &str) -> String {
    let h = Sha256::digest(name.as_bytes());
    let mut b = [0u8; 16];
    b.copy_from_slice(&h[..16]);
    b[6] = (b[6] & 0x0f) | 0x50;
    b[8] = (b[8] & 0x3f) | 0x80;
    let x: String = b.iter().map(|v| format!("{v:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &x[0..8],
        &x[8..12],
        &x[12..16],
        &x[16..20],
        &x[20..32]
    )
}

pub fn import_plain(t: &str) -> Imported {
    let mut out = Imported::default();
    for l in t
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        match detect(l).map(|k| Ioc::new(k, l)) {
            Some(Ok(i)) => out.iocs.push(i),
            Some(Err(e)) => out.skipped.push(format!("{l}: {e}")),
            None => out.skipped.push(format!(
                "{l}: kind not recognised (use CSV with a kind column)"
            )),
        }
    }
    out
}

pub fn import_csv(t: &str) -> Imported {
    let mut out = Imported::default();
    let mut r = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .from_reader(t.as_bytes());
    for (n, rec) in r.records().enumerate() {
        let Ok(rec) = rec else {
            out.skipped.push(format!("line {}: not CSV", n + 1));
            continue;
        };
        let get = |i: usize| rec.get(i).unwrap_or("").trim().to_string();
        if n == 0 && get(0).eq_ignore_ascii_case("kind") {
            continue;
        }
        let Some(kind) =
            IocKind::parse(&get(0)).or_else(|| detect(&get(0)).filter(|_| get(1).is_empty()))
        else {
            out.skipped
                .push(format!("line {}: unknown kind \"{}\"", n + 1, get(0)));
            continue;
        };
        let value = if IocKind::parse(&get(0)).is_some() {
            get(1)
        } else {
            get(0)
        };
        match Ioc::new(kind, &value) {
            Ok(mut i) => {
                i.note = get(2).replace(FORBIDDEN, " ");
                i.expires = parse_date(&get(3));
                out.iocs.push(i);
            }
            Err(e) => out.skipped.push(format!("line {}: {value}: {e}", n + 1)),
        }
    }
    out
}

/// `YYYY-MM-DD` or Unix seconds.
fn parse_date(s: &str) -> Option<i64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    s.parse::<i64>()
        .ok()
        .or_else(|| super::parse::parse_datetime(s))
}

/// CSV with a header: kind, value, note, expires (YYYY-MM-DD), source.
pub fn to_csv(iocs: &[Ioc]) -> String {
    let mut w = csv::Writer::from_writer(Vec::new());
    let _ = w.write_record(["kind", "value", "note", "expires", "source"]);
    for i in iocs {
        let exp: String = i
            .expires
            .map(|e| crate::history::format_utc(e).chars().take(10).collect())
            .unwrap_or_default();
        let _ = w.write_record([
            i.kind.as_str(),
            &i.value,
            &defuse(&i.note),
            &exp,
            &defuse(&i.source),
        ]);
    }
    String::from_utf8(w.into_inner().unwrap_or_default()).unwrap_or_default()
}

/// Spreadsheet formula injection guard, as the history export does (#111).
fn defuse(s: &str) -> String {
    if s.starts_with(['=', '+', '-', '@']) {
        format!("'{s}")
    } else {
        s.to_string()
    }
}

pub fn to_plain(iocs: &[Ioc]) -> String {
    iocs.iter().map(|i| format!("{}\n", i.value)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_plain_csv_and_stix() {
        let p = import(
            "198.51.100.7\n# comment\nbad.example.net\n/tmp/.k/run\nwhat?\n",
            "list",
        );
        assert_eq!(p.iocs.len(), 3);
        assert_eq!(p.skipped.len(), 1);
        assert_eq!(p.iocs[0].source, "list");
        let c = import(
            "kind,value,note,expires\nip,192.0.2.9,C2,2027-01-31\nproc,kdevtmpfs,miner,\nfoo,bar,,\n",
            "csv",
        );
        assert_eq!(c.iocs.len(), 2);
        assert_eq!(c.iocs[0].note, "C2");
        assert!(c.iocs[0].expires.is_some());
        assert_eq!(c.skipped.len(), 1);
        let s = import(
            r#"{"type":"bundle","objects":[
              {"type":"indicator","name":"C2","pattern":"[ipv4-addr:value = '203.0.113.5']","pattern_type":"stix"},
              {"type":"indicator","pattern":"[file:hashes.'SHA-256' = 'aec070645fe53ee3b3763059376134f058cc337247c978add178b6ccdfb0019f']"},
              {"type":"indicator","pattern":"[url:value = 'http://x']"},
              {"type":"malware","name":"x"}]}"#,
            "feed",
        );
        assert_eq!(s.iocs.len(), 2);
        assert_eq!(s.iocs[1].kind, IocKind::Sha256);
        assert_eq!(s.skipped.len(), 1);
    }

    #[test]
    fn exports_round_trip() {
        let mut a = Ioc::new(IocKind::Ip, "192.0.2.9").unwrap();
        a.note = "=cmd".into();
        let b = Ioc::new(IocKind::Proc, "kdevtmpfs").unwrap();
        let csv = to_csv(&[a.clone(), b.clone()]);
        assert!(csv.contains("'=cmd"), "{csv}");
        let back = import(&csv, "x");
        assert_eq!(back.iocs.len(), 2);
        let json = to_stix(&[a, b], 1_797_200_000);
        let again = import(&json, "x");
        assert_eq!(again.iocs.len(), 1);
        assert_eq!(again.iocs[0].value, "192.0.2.9");
    }
}
