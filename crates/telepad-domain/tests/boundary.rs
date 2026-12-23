//! The domain and the application layer reach nothing outside (#302): no
//! files, processes, network, environment or clock, and no crate that does.

use std::path::Path;

const NOT_IN_CODE: [&str; 11] = [
    "std::fs",
    "std::process",
    "std::net::Tcp",
    "std::net::Udp",
    "std::env::var",
    "SystemTime::now",
    "Instant::now",
    ".canonicalize()",
    ".exists()",
    "current_dir()",
    "from_file(", // minisign-verify can read files
];

/// The libraries the two crates may name; all of them only compute.
const LIBRARIES: [&str; 11] = [
    "telepad-domain",
    "encoding_rs",
    "minisign-verify",
    "pulldown-cmark",
    "regex",
    "semver",
    "serde",
    "serde_json", // tests only
    "sha2",
    "thiserror",
    "zeroize",
];

fn sources(dir: &Path, found: &mut Vec<String>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            sources(&p, found);
        } else if p.extension().is_some_and(|x| x == "rs") {
            // A checkout on Windows may have CRLF line ends.
            let text = std::fs::read_to_string(&p).unwrap().replace("\r\n", "\n");
            let test_file = p
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("tests"));
            let code = text.split("#[cfg(test)]\nmod ").next().unwrap_or_default();
            for bad in NOT_IN_CODE {
                if !test_file && code.contains(bad) {
                    found.push(format!("{}: {bad}", p.display()));
                }
            }
        }
    }
}

#[test]
fn nothing_outside_is_reached() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut found = Vec::new();
    for c in ["telepad-domain", "telepad-app"] {
        sources(&here.join("..").join(c).join("src"), &mut found);
    }
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn only_libraries_that_compute() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    for c in ["telepad-domain", "telepad-app"] {
        let toml = std::fs::read_to_string(here.join("..").join(c).join("Cargo.toml")).unwrap();
        let mut section = String::new();
        for line in toml.lines().map(str::trim) {
            if line.starts_with('[') {
                section = line.to_string();
                continue;
            }
            if !section.contains("dependencies") || line.is_empty() || line.starts_with('#') {
                continue;
            }
            let name = line.split(['.', ' ', '=']).next().unwrap_or_default();
            assert!(LIBRARIES.contains(&name), "{c}: {name}");
            assert!(
                name != "serde_json" || section == "[dev-dependencies]",
                "{c}: JSON is read and written in telepad-core"
            );
        }
    }
}
