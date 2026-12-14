//! The approved state of a host (#237): startup entries, SSH keys of every
//! account, outbound destinations, web root scripts and known web pages. The
//! first read of a host is proposed as the baseline ("Approve all"); after
//! that anything new or changed is a finding until it is approved.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// One startup entry the host listed: a file or one meaningful line of it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    /// cron, cronscript, at, systemd, usersystemd, rclocal, initd, xinetd,
    /// profiled, preload, autostart, dotfile.
    pub kind: String,
    pub path: String,
    /// Empty for a file entry.
    pub line: String,
    /// File entries: uid|mode|mtime and the SHA-256 (or `link:<target>`).
    pub meta: String,
    pub sha: String,
}

impl Entry {
    /// `F|kind|path|uid|mode|mtime|sha` or `L|kind|path|line`.
    pub fn parse(l: &str) -> Option<Self> {
        if let Some(rest) = l.strip_prefix("F|") {
            let f: Vec<&str> = rest.splitn(6, '|').collect();
            if f.len() < 6 {
                return None;
            }
            return Some(Entry {
                kind: f[0].into(),
                path: f[1].into(),
                meta: format!("{}|{}|{}", f[2], f[3], f[4]),
                sha: f[5].trim().into(),
                ..Default::default()
            });
        }
        let rest = l.strip_prefix("L|")?;
        let mut p = rest.splitn(3, '|');
        let kind = p.next()?.to_string();
        let path = p.next()?.to_string();
        let line = super::mask(p.next()?.trim());
        (!line.is_empty()).then_some(Entry {
            kind,
            path,
            line,
            ..Default::default()
        })
    }

    pub fn is_line(&self) -> bool {
        !self.line.is_empty()
    }

    /// The owner uid of a file entry.
    pub fn uid(&self) -> &str {
        self.meta.split('|').next().unwrap_or("")
    }

    /// Mode of a file entry (`-rw-r--r--`).
    pub fn mode(&self) -> &str {
        self.meta.split('|').nth(1).unwrap_or("")
    }

    /// The baseline item for it. Files are compared by content, owner and
    /// mode (never mtime: a touch alone is not a change); line kinds only by
    /// their lines, so an edited crontab shows the new line.
    pub fn item(&self) -> Item {
        if self.is_line() {
            Item::new(format!("line|{}|{}", self.path, self.line), "")
        } else {
            Item::new(
                format!("file|{}", self.path),
                format!("{}|{}|{}", self.uid(), self.mode(), self.sha),
            )
        }
    }
}

/// One approvable thing: a key and the fingerprint it was approved with.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Item {
    /// `file|<path>`, `line|<path>|<line>`, `key|<user>|<fingerprint>`,
    /// `dest|<program>|<port>`, `web|<path>`, `page|<path>`.
    pub key: String,
    pub fp: String,
}

impl Item {
    pub fn new(key: impl Into<String>, fp: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            fp: fp.into(),
        }
    }

    pub fn kind(&self) -> &str {
        self.key.split('|').next().unwrap_or("")
    }
}

/// A host's approved items (`update.db` `sec_baseline`), key → (fingerprint,
/// approved at, Unix seconds).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Baseline {
    pub items: BTreeMap<String, (String, i64)>,
}

/// How an item compares with the baseline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Diff {
    Same,
    New,
    Changed,
}

impl Baseline {
    /// Nothing approved yet: findings of #237 wait for "Approve all".
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn diff(&self, it: &Item) -> Diff {
        match self.items.get(&it.key) {
            None => Diff::New,
            Some((fp, _)) if *fp == it.fp => Diff::Same,
            Some(_) => Diff::Changed,
        }
    }

    pub fn approve(&mut self, it: &Item, at: i64) {
        self.items.insert(it.key.clone(), (it.fp.clone(), at));
    }

    /// Items approved before but not seen now (shown as information only).
    pub fn gone<'a>(
        &'a self,
        seen: &'a [Item],
        kinds: &'a [&str],
    ) -> impl Iterator<Item = &'a str> + 'a {
        self.items.keys().filter_map(move |k| {
            let kind = k.split('|').next().unwrap_or("");
            (kinds.contains(&kind) && !seen.iter().any(|s| &s.key == k)).then_some(k.as_str())
        })
    }
}

/// Every baseline item of a host's facts: startup entries, keys and
/// outbound destinations (the slow and live tiers of #237) plus web root
/// scripts of the application scan (#240).
pub fn items(
    slow: Option<&super::SlowSec>,
    live: Option<&super::LiveSec>,
    scan: Option<&super::AppScan>,
) -> Vec<Item> {
    let mut v = Vec::new();
    if let Some(s) = slow {
        v.extend(s.startup.iter().map(Entry::item));
        v.extend(s.keys.iter().map(key_item));
    }
    if let Some(l) = live {
        v.extend(
            l.conns
                .iter()
                .filter(|c| c.outbound && super::eval::public_ip(&c.remote_ip))
                .map(dest_item),
        );
    }
    if let Some(a) = scan {
        v.extend(a.scripts.iter().map(web_item));
    }
    v.sort();
    v.dedup_by(|a, b| a.key == b.key);
    v
}

pub fn key_item(k: &super::AccountKey) -> Item {
    Item::new(format!("key|{}|{}", k.user, k.fingerprint), "")
}

/// Destinations are approved by program and port: a CDN's addresses change,
/// the program and port that talk to it do not.
pub fn dest_item(c: &super::Conn) -> Item {
    let p = if c.process.is_empty() {
        "?"
    } else {
        &c.process
    };
    Item::new(format!("dest|{p}|{}", c.remote_port), "")
}

pub fn web_item(f: &super::WebFile) -> Item {
    Item::new(
        format!("web|{}", f.path),
        f.mtime.map(|t| t.to_string()).unwrap_or_default(),
    )
}

pub fn page_item(path: &str) -> Item {
    Item::new(format!("page|{path}"), "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_parse_files_and_lines() {
        let f = Entry::parse("F|cron|/etc/cron.d/backup|0|-rw-r--r--|1796000000|abc123").unwrap();
        assert_eq!(
            (f.kind.as_str(), f.path.as_str(), f.sha.as_str()),
            ("cron", "/etc/cron.d/backup", "abc123")
        );
        assert_eq!((f.uid(), f.mode()), ("0", "-rw-r--r--"));
        assert_eq!(f.item().key, "file|/etc/cron.d/backup");
        assert_eq!(f.item().fp, "0|-rw-r--r--|abc123");
        let l = Entry::parse(
            "L|cron|/etc/cron.d/backup|0 2 * * * root mysqldump --password=hunter2 x | gzip",
        )
        .unwrap();
        assert!(l.is_line());
        assert!(
            !l.line.contains("hunter2"),
            "secrets are masked: {}",
            l.line
        );
        assert!(
            l.item()
                .key
                .starts_with("line|/etc/cron.d/backup|0 2 * * *")
        );
        assert!(Entry::parse("L|cron|/etc/x|").is_none());
        assert!(Entry::parse("N|/var/spool/cron").is_none());
    }

    #[test]
    fn diff_tells_new_changed_and_same() {
        let mut b = Baseline::default();
        let a = Item::new("file|/etc/rc.local", "0|-rwxr-xr-x|aa");
        assert_eq!(b.diff(&a), Diff::New);
        b.approve(&a, 10);
        assert_eq!(b.diff(&a), Diff::Same);
        assert_eq!(
            b.diff(&Item::new("file|/etc/rc.local", "0|-rwxr-xr-x|bb")),
            Diff::Changed
        );
        let seen = vec![];
        assert_eq!(
            b.gone(&seen, &["file"]).collect::<Vec<_>>(),
            vec!["file|/etc/rc.local"]
        );
        assert_eq!(b.gone(&seen, &["key"]).count(), 0);
    }
}
