//! No parser may panic on what a host prints (#315): the recorded answers,
//! damaged at random (always the same way), go through all of them.

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use telepad_domain as d;

/// xorshift64: the same numbers on every run.
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

fn collect_files(dir: &Path, out: &mut Vec<(String, String)>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            collect_files(&p, out);
        } else if let Ok(t) = std::fs::read_to_string(&p) {
            out.push((p.display().to_string(), t));
        }
    }
}

fn damage(text: &str, r: &mut Random) -> String {
    const JUNK: [char; 19] = [
        'é', '€', '😀', '\t', ' ', '|', ':', '-', '"', '{', '[', '\u{1f}', '\n', '9', '=', '%',
        '/', '\0', 'İ',
    ];
    const NUMBERS: [&str; 4] = ["99999999999999999999", "-1", "18446744073709551615", "NaN"];
    let mut c: Vec<char> = text.chars().collect();
    for _ in 0..=r.below(40) {
        if c.is_empty() {
            break;
        }
        let i = r.below(c.len());
        match r.below(5) {
            0 => c[i] = JUNK[r.below(JUNK.len())],
            1 => {
                c.remove(i);
            }
            2 => c.insert(i, JUNK[r.below(JUNK.len())]),
            3 => {
                let end = (i + r.below(60)).min(c.len());
                c.drain(i..end);
            }
            _ => {
                c.splice(i..=i, NUMBERS[r.below(4)].chars());
            }
        }
    }
    c.into_iter().collect()
}

fn parse_everything(t: &str) {
    let _ = telepad_core::files::markup::markdown(t);
    let _ = telepad_core::files::latex::latex(t);
    let report = telepad_core::parse::parse_report(t);
    let _ = (report.cpu_text(), report.graphics());
    let settings = d::security::Settings::default();
    let baseline = d::security::baseline::Baseline::default();
    for r in d::security::parse::runs(t) {
        d::security::parse::live(&r);
        d::security::parse::slow(&r);
        d::security::parse::integrity(&r);
        d::security::parse::appscan(&r);
        d::certs::parse(&r);
        d::seclog::read(&r, &settings, &baseline);
        d::security::ioc::parse_hunt(&r);
    }
    d::login_log::parse(t);
    let _ = d::authorized_keys::parse_list(t);
    d::authorized_keys::parse_authorized_keys(t);
    telepad_core::docker_actions::parse_run_info("web", t);
    d::config::parse_inventory(t);
    telepad_core::store::parse_pasted(t);
    let lines: Vec<String> = t.lines().map(Into::into).collect();
    telepad_core::cluster::parse_swarm(&lines);
    d::cluster::parse_kube(&lines);
    let b = t.as_bytes();
    let _ = telepad_core::portainer::parse_response(b);
    let _ = telepad_core::portainer::parse_status(b);
    let _ = telepad_core::portainer::parse_endpoints(b);
    let _ = telepad_core::portainer::parse_stacks(b);
    let _ = telepad_core::portainer::parse_containers(b);
}

thread_local! {
    static WHERE: RefCell<String> = const { RefCell::new(String::new()) };
}

#[test]
fn damaged_answers_never_panic() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    collect_files(&crates.join("telepad-domain/tests/fixtures"), &mut files);
    collect_files(&crates.join("telepad-core/tests/fixtures"), &mut files);
    files.sort();
    assert!(files.len() > 15);

    let quiet = std::panic::take_hook();
    std::panic::set_hook(Box::new(|i| {
        WHERE.with(|w| *w.borrow_mut() = i.to_string())
    }));
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    let mut failed = std::collections::BTreeSet::new();
    for n in 0..6_000 {
        let (name, text) = &files[n % files.len()];
        let bad = damage(text, &mut random);
        if catch_unwind(AssertUnwindSafe(|| parse_everything(&bad))).is_err() {
            failed.insert(WHERE.with(|w| format!("{} ({name})", w.borrow())));
        }
    }
    std::panic::set_hook(quiet);
    assert!(failed.is_empty(), "{failed:#?}");
}
