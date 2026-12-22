//! System facts of a Mac (#306): the `===MACOS===` section of `script.sh`
//! (`sw_vers`, `sysctl`, `vm_stat`, `top`), for what the Linux sections read
//! from `/proc` and os-release. Pure parsing; what does not parse stays empty.

use crate::model::{CoreKind, HostReport, Memory};

/// Fill `r` from the section's lines. The daily and the live part may each be
/// missing: only their own fields stay empty.
pub fn apply(lines: &[String], r: &mut HostReport) {
    let value = |key: &str| {
        lines
            .iter()
            .filter_map(|l| l.split_once('='))
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.trim())
            .filter(|v| !v.is_empty())
    };
    if let Some(name) = value("osname") {
        r.os_name = name.to_string();
        r.os_version_id = value("osversion").unwrap_or_default().to_string();
        r.os_id = "macos".into();
        r.os_pretty = format!("{name} {}", r.os_version_id).trim().to_string();
    }
    if let Some(cpu) = value("cpu") {
        r.cpu_model = cpu.to_string();
    }
    if let Some(n) = value("cores").and_then(|v| v.parse().ok()) {
        r.cpu_cores = Some(n).filter(|&n| n > 0);
    }
    r.cpu_core_kinds = core_kinds(lines);
    if let (Some(now), Some(boot)) = (
        value("now").and_then(|v| v.parse::<u64>().ok()),
        value("boot").and_then(boot_secs),
    ) {
        r.uptime_secs = now.checked_sub(boot);
    }
    if let Some(l) = value("load").and_then(load) {
        r.load_avg = Some(l);
    }
    if let Some(total) = value("memsize").and_then(|v| v.parse::<u64>().ok()) {
        r.memory = memory(total, lines, value("swap").unwrap_or_default());
    }
    if let Some(l) = lines.iter().find_map(|l| l.strip_prefix("CPU usage:")) {
        r.cpu_usage_pct = cpu_usage(l);
    }
}

/// `corekind=8|Performance` lines; one kind only says nothing more than the
/// number of cores.
fn core_kinds(lines: &[String]) -> Vec<CoreKind> {
    let kinds: Vec<CoreKind> = lines
        .iter()
        .filter_map(|l| l.strip_prefix("corekind=")?.split_once('|'))
        .enumerate()
        .filter_map(|(i, (n, name))| {
            // Before macOS 12.3 the levels had no names.
            let name = match (name.trim(), i) {
                ("", 0) => "performance".to_string(),
                ("", 1) => "efficiency".to_string(),
                ("", _) => return None,
                (n, _) => n.to_lowercase(),
            };
            let count = n.trim().parse().ok().filter(|&n| n > 0)?;
            Some(CoreKind { name, count })
        })
        .collect();
    if kinds.len() > 1 { kinds } else { Vec::new() }
}

/// `{ sec = 1734660000, usec = 0 } Fri Dec 20 …`
fn boot_secs(v: &str) -> Option<u64> {
    let (_, rest) = v.split_once("sec = ")?;
    rest.split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}

/// `{ 1.84 1.62 1.55 }`
fn load(v: &str) -> Option<[f32; 3]> {
    let n: Vec<f32> = v
        .split_whitespace()
        .filter_map(|x| x.parse().ok())
        .collect();
    <[f32; 3]>::try_from(n).ok()
}

/// Used memory as Activity Monitor counts it: application memory (anonymous
/// pages that cannot be purged), wired and compressed. Files kept in memory
/// are available.
fn memory(total: u64, lines: &[String], swap: &str) -> Option<Memory> {
    let page: u64 = lines
        .iter()
        .find_map(|l| l.split_once("page size of ")?.1.split(' ').next())?
        .parse()
        .ok()?;
    let pages = |name: &str| -> Option<u64> {
        lines
            .iter()
            .filter_map(|l| l.split_once(':'))
            .find(|(k, _)| *k == name)?
            .1
            .trim()
            .trim_end_matches('.')
            .parse()
            .ok()
    };
    let app = pages("Anonymous pages")?.saturating_sub(pages("Pages purgeable").unwrap_or(0));
    let used = app
        .saturating_add(pages("Pages wired down")?)
        .saturating_add(pages("Pages occupied by compressor").unwrap_or(0))
        .saturating_mul(page);
    Some(Memory {
        total_kb: total / 1024,
        available_kb: total.saturating_sub(used) / 1024,
        swap_total_kb: swap_kb(swap, "total").unwrap_or(0),
        swap_free_kb: swap_kb(swap, "free").unwrap_or(0),
    })
}

/// `total = 2048.00M  used = 1024.50M  free = 1023.50M  (encrypted)`
fn swap_kb(v: &str, key: &str) -> Option<u64> {
    let (_, rest) = v.split_once(&format!("{key} = "))?;
    let mb: f64 = rest.split('M').next()?.trim().parse().ok()?;
    Some((mb.max(0.0) * 1024.0) as u64)
}

/// ` 6.12% user, 3.40% sys, 90.47% idle`
fn cpu_usage(v: &str) -> Option<f32> {
    let idle: f32 = v
        .split(',')
        .find_map(|p| p.trim().strip_suffix("% idle"))?
        .trim()
        .parse()
        .ok()?;
    Some((100.0 - idle).clamp(0.0, 100.0))
}

#[cfg(test)]
mod tests {
    use crate::model::CoreKind;
    use crate::parse::parse_report;

    const APPLE: &str = include_str!("../tests/fixtures/macos_apple.txt");
    const INTEL: &str = include_str!("../tests/fixtures/macos_intel.txt");

    #[test]
    fn an_apple_silicon_mac_says_what_it_is() {
        let r = parse_report(APPLE, |_| None);
        assert_eq!(r.cpu_model, "Apple M2 Pro");
        assert_eq!(r.cpu_cores, Some(12));
        assert_eq!(
            r.cpu_text().as_deref(),
            Some("Apple M2 Pro (12 cores: 8 performance + 4 efficiency)")
        );
        assert_eq!(
            (r.os_pretty.as_str(), r.os_id.as_str()),
            ("macOS 15.1", "macos")
        );
        assert_eq!(r.uptime_secs, Some(3 * 86400 + 3600));
        assert_eq!(r.load_avg, Some([1.84, 1.62, 1.55]));
        assert!((r.cpu_usage_pct.unwrap() - 9.53).abs() < 0.01);
        let m = r.memory.unwrap();
        assert_eq!(m.total_kb, 32 * 1024 * 1024);
        // (600000 - 20000 + 150000 + 70000) pages of 16 KiB.
        assert_eq!(m.used_kb(), 800_000 * 16);
        assert_eq!((m.swap_total_kb, m.swap_free_kb), (2_097_152, 1_048_064));
        assert_eq!(r.disks.len(), 1);
    }

    #[test]
    fn an_intel_mac_has_no_kinds_of_cores() {
        let r = parse_report(INTEL, |_| None);
        assert!(r.cpu_core_kinds.is_empty());
        assert_eq!(
            r.cpu_text().as_deref(),
            Some("Intel(R) Core(TM) i7-9750H CPU @ 2.60GHz (12 cores)")
        );
        assert_eq!(r.os_pretty, "macOS 13.6.1");
        assert!(r.memory.is_some() && r.uptime_secs.is_some() && r.cpu_usage_pct.is_some());
    }

    /// Real output of a virtual Apple Silicon Mac (GitHub's CI runner).
    #[test]
    fn a_virtual_mac_with_one_kind_of_cores() {
        let r = parse_report(include_str!("../tests/fixtures/macos_vm.txt"), |_| None);
        assert_eq!(
            r.cpu_text().as_deref(),
            Some("Apple M1 (Virtual) (3 cores)"),
            "the only kind, Standard, says nothing"
        );
        assert_eq!(r.uptime_secs, Some(236));
        assert_eq!(r.load_avg, Some([21.69, 21.63, 11.06]));
        let m = r.memory.unwrap();
        assert_eq!(m.used_kb(), (67_213 - 403 + 57_626 + 35_807) * 16);
        assert_eq!(m.swap_total_kb, 0);
    }

    #[test]
    fn missing_tools_leave_their_fields_empty() {
        let without = |drop: &[&str]| {
            let text: Vec<&str> = APPLE
                .lines()
                .filter(|l| !drop.iter().any(|d| l.starts_with(d)))
                .collect();
            parse_report(&text.join("\n"), |_| None)
        };
        let r = without(&["CPU usage"]);
        assert!(r.cpu_usage_pct.is_none() && r.memory.is_some());
        let r = without(&["Mach", "Pages", "Anonymous"]);
        assert!(r.memory.is_none() && r.cpu_usage_pct.is_some());
        // No sysctl at all; sw_vers still answers.
        let r = without(&["cpu=", "cores=", "corekind=", "boot=", "load=", "memsize="]);
        assert_eq!(r.cpu_text(), None);
        assert!(r.uptime_secs.is_none() && r.load_avg.is_none() && r.memory.is_none());
        assert_eq!(r.os_pretty, "macOS 15.1");
        // No sw_vers: the kernel's name as before.
        assert_eq!(without(&["os"]).os_pretty, "Darwin 24.1.0");
    }

    #[test]
    fn kinds_of_cores_keep_the_names_macos_gives() {
        let kinds = |l: &[&str]| {
            let l: Vec<String> = l.iter().map(|s| s.to_string()).collect();
            super::core_kinds(&l)
        };
        let k = |name: &str, count| CoreKind {
            name: name.into(),
            count,
        };
        assert_eq!(
            kinds(&["corekind=4|", "corekind=4|"]),
            [k("performance", 4), k("efficiency", 4)]
        );
        assert_eq!(
            kinds(&["corekind=6|Super", "corekind=12|Performance"]),
            [k("super", 6), k("performance", 12)]
        );
        assert!(kinds(&["corekind=3|Performance"]).is_empty(), "a VM");
        assert!(kinds(&["corekind=x|A", "corekind=0|B"]).is_empty());
    }
}
