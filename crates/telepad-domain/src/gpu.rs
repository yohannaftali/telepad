//! Graphics adapters (#216): pure parsers and the join of what each source
//! reports. No I/O here.
//!
//! Sources (all read-only, no driver, no administrator rights):
//! - `===GPUINFO===` (daily tier): Linux `/sys/class/drm/card*/device`
//!   (`slot|vendor|device|driver|vram_total|lspci name`), macOS
//!   `system_profiler SPDisplaysDataType`;
//! - `===NVIDIA===` (every round): `nvidia-smi`, extended by #216 with bus id,
//!   driver, memory and load;
//! - `===GPULOAD===` (every round): `amdgpu`'s `mem_info_vram_used` and
//!   `gpu_busy_percent`;
//! - Windows (My Computer): WMI `Win32_VideoController` for the adapters that
//!   are present, the display class registry keys for the real VRAM size
//!   (`Win32_VideoController.AdapterRAM` is 32-bit and stops at 4 GB).

use serde::{Deserialize, Serialize};

/// One graphics adapter. The daily tier fills the static part (name, bus,
/// vendor, driver, VRAM size); live readings come from the round's
/// `nvidia-smi` / `amdgpu` lines and are joined by [`graphics`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Gpu {
    pub name: String,
    /// PCI address (`0000:01:00.0`); empty when the source does not say.
    pub pci: String,
    pub vendor: String,
    /// Driver version (Windows, `nvidia-smi`) or the kernel driver (Linux).
    pub driver: String,
    pub vram_bytes: Option<u64>,
    /// Uses system memory (Apple silicon, integrated graphics on macOS).
    pub shared: bool,
    pub vram_used_bytes: Option<u64>,
    pub load_pct: Option<f32>,
    pub power_w: Option<f32>,
    pub power_limit_w: Option<f32>,
}

impl Gpu {
    /// "8.0 GiB", "shared with system memory", or empty.
    pub fn vram_text(&self) -> String {
        match self.vram_bytes {
            Some(b) if self.shared => format!("{} (shared)", crate::model::human_kb(b / 1024)),
            Some(b) => crate::model::human_kb(b / 1024),
            None if self.shared => "shared with system memory".into(),
            None => String::new(),
        }
    }

    /// "3.6 GiB (45%)" or empty.
    pub fn used_text(&self) -> String {
        let Some(u) = self.vram_used_bytes else {
            return String::new();
        };
        match self.vram_bytes.filter(|&t| t > 0) {
            Some(t) => format!(
                "{} ({:.0}%)",
                crate::model::human_kb(u / 1024),
                u as f64 * 100.0 / t as f64
            ),
            None => crate::model::human_kb(u / 1024),
        }
    }

    /// "9%" or empty.
    pub fn load_text(&self) -> String {
        self.load_pct
            .map(|p| format!("{p:.0}%"))
            .unwrap_or_default()
    }

    /// "49.5 W / 310 W", "49.5 W" or empty.
    pub fn power_text(&self) -> String {
        match (self.power_w, self.power_limit_w) {
            (Some(w), Some(l)) => format!("{w:.1} W / {l:.0} W"),
            (Some(w), None) => format!("{w:.1} W"),
            (None, Some(l)) => format!("limit {l:.0} W"),
            (None, None) => String::new(),
        }
    }

    /// One line for `telepad-check`.
    pub fn summary(&self) -> String {
        let mut parts = vec![self.name.clone()];
        let mut add = |label: &str, v: String| {
            if !v.is_empty() {
                parts.push(format!("{label}{v}"));
            }
        };
        add("driver ", self.driver.clone());
        add("VRAM ", self.vram_text());
        add("used ", self.used_text());
        add("load ", self.load_text());
        add("power ", self.power_text());
        parts.join(" · ")
    }
}

/// PCI vendor ids → names.
fn vendor_name(id: &str) -> Option<&'static str> {
    Some(match id.trim().to_ascii_lowercase().as_str() {
        "0x10de" => "NVIDIA",
        "0x1002" | "0x1022" => "AMD",
        "0x8086" => "Intel",
        "0x106b" => "Apple",
        "0x5143" => "Qualcomm",
        _ => return None,
    })
}

/// Display adapters that are not graphics cards: BMC / server VGA, virtual
/// machines' display devices, boot frame buffers. A VM or a server with only
/// these shows no Graphics section.
fn not_a_gpu(vendor_id: &str, driver: &str, name: &str) -> bool {
    const VENDORS: [&str; 8] = [
        "0x1a03", // ASPEED (BMC)
        "0x102b", // Matrox (server VGA)
        "0x1234", // QEMU / bochs
        "0x15ad", // VMware
        "0x1af4", // virtio
        "0x1b36", // Red Hat QXL
        "0x80ee", // VirtualBox
        "0x1414", // Hyper-V
    ];
    const DRIVERS: [&str; 14] = [
        "ast",
        "mgag200",
        "simpledrm",
        "simple-framebuffer",
        "efifb",
        "bochs",
        "bochs-drm",
        "cirrus",
        "cirrus-qemu",
        "qxl",
        "virtio_gpu",
        "vmwgfx",
        "hyperv_drm",
        "vboxvideo",
    ];
    const NAMES: [&str; 6] = [
        "microsoft basic",
        "microsoft remote display",
        "microsoft hyper-v",
        "vmware svga",
        "virtualbox",
        "parsec virtual",
    ];
    let v = vendor_id.trim().to_ascii_lowercase();
    let n = name.to_ascii_lowercase();
    VENDORS.contains(&v.as_str())
        || DRIVERS.contains(&driver.trim())
        || NAMES.iter().any(|p| n.starts_with(p))
}

/// `===GPUINFO===`: Linux `slot|vendor|device|driver|vram_total|name` lines
/// and / or macOS `system_profiler SPDisplaysDataType` text.
pub fn parse_gpuinfo(lines: &[String]) -> Vec<Gpu> {
    let mut out: Vec<Gpu> = Vec::new();
    let mut mac: Option<Gpu> = None;
    for l in lines {
        if l.contains('|') {
            let p: Vec<&str> = l.splitn(6, '|').map(str::trim).collect();
            if p.len() < 6 || p[0].is_empty() {
                continue;
            }
            let (slot, vid, did, drv, vram, lspci) = (p[0], p[1], p[2], p[3], p[4], p[5]);
            if not_a_gpu(vid, drv, lspci) {
                continue;
            }
            let vendor = vendor_name(vid).unwrap_or(vid).to_string();
            let name = if lspci.is_empty() {
                format!("{vendor} graphics {did}")
            } else {
                lspci.to_string()
            };
            out.push(Gpu {
                name,
                pci: slot.to_string(),
                vendor,
                driver: drv.to_string(),
                vram_bytes: vram.parse().ok().filter(|&b| b > 0),
                ..Default::default()
            });
            continue;
        }
        let Some((k, v)) = l.trim().split_once(':') else {
            continue;
        };
        let v = v.trim();
        match k.trim() {
            "Chipset Model" => {
                out.extend(mac.take());
                mac = Some(Gpu {
                    name: v.to_string(),
                    ..Default::default()
                });
            }
            "Vendor" => {
                if let Some(g) = mac.as_mut() {
                    // "Apple (0x106b)", "Intel", "sppci_vendor_Apple"
                    let id = v
                        .split_once('(')
                        .map(|(_, r)| r.trim_end_matches(')'))
                        .and_then(vendor_name);
                    let plain = v
                        .split('(')
                        .next()
                        .unwrap_or(v)
                        .trim()
                        .trim_start_matches("sppci_vendor_");
                    g.vendor = id.unwrap_or(plain).to_string();
                }
            }
            k if k.starts_with("VRAM") => {
                if let Some(g) = mac.as_mut() {
                    g.vram_bytes = mac_size(v);
                    g.shared = k.contains("Dynamic") || k.contains("Shared");
                }
            }
            _ => {}
        }
    }
    out.extend(mac);
    // Apple silicon reports no VRAM: its GPU uses the system memory.
    for g in &mut out {
        if g.pci.is_empty() && g.vram_bytes.is_none() && g.vendor == "Apple" {
            g.shared = true;
        }
    }
    out
}

/// "8 GB", "1536 MB" → bytes.
fn mac_size(v: &str) -> Option<u64> {
    let mut it = v.split_whitespace();
    let n: f64 = it.next()?.parse().ok()?;
    let mul = match it.next()?.to_ascii_uppercase().as_str() {
        "GB" => 1u64 << 30,
        "MB" => 1 << 20,
        "KB" => 1 << 10,
        _ => return None,
    };
    Some((n * mul as f64) as u64)
}

/// `===GPULOAD===`: `slot|vram_used_bytes|busy_percent` (amdgpu).
pub fn parse_gpuload(lines: &[String]) -> Vec<Gpu> {
    lines
        .iter()
        .filter_map(|l| {
            let p: Vec<&str> = l.split('|').map(str::trim).collect();
            if p.len() < 3 || p[0].is_empty() {
                return None;
            }
            Some(Gpu {
                pci: p[0].to_string(),
                vram_used_bytes: p[1].parse().ok(),
                load_pct: p[2]
                    .parse::<f32>()
                    .ok()
                    .filter(|x| (0.0..=100.0).contains(x)),
                ..Default::default()
            })
        })
        .filter(|g| g.vram_used_bytes.is_some() || g.load_pct.is_some())
        .collect()
}

/// The fields `nvidia-smi` is asked for since #216, after the five of #193.
pub const NVIDIA_EXTRA: &str =
    "pci.bus_id,driver_version,memory.total,memory.used,utilization.gpu,power.limit";

/// `nvidia-smi` lines with the [`NVIDIA_EXTRA`] fields (older drivers that
/// reject one of them give the #193 lines, which hold no adapter facts and
/// are skipped here). The name may hold commas: fields are counted from the
/// end.
pub fn parse_nvidia_gpus(lines: &[String]) -> Vec<Gpu> {
    let mut out = Vec::new();
    for l in lines {
        let p: Vec<&str> = l.split(',').map(str::trim).collect();
        let n = p.len();
        if n < 11 || p[0].parse::<u32>().is_err() || !is_bus_id(p[n - 6]) {
            continue;
        }
        let num = |v: &str| v.parse::<f32>().ok().filter(|x| x.is_finite() && *x >= 0.0);
        let mib = |v: &str| num(v).map(|m| (f64::from(m) * 1_048_576.0) as u64);
        out.push(Gpu {
            name: p[1..n - 9].join(", "),
            pci: bus_id(p[n - 6]),
            vendor: "NVIDIA".into(),
            driver: p[n - 5].to_string(),
            vram_bytes: mib(p[n - 4]).filter(|&b| b > 0),
            vram_used_bytes: mib(p[n - 3]),
            load_pct: num(p[n - 2]).filter(|x| *x <= 100.0),
            power_w: num(p[n - 7]),
            power_limit_w: num(p[n - 1]).filter(|&w| w > 0.0),
            ..Default::default()
        });
    }
    out
}

pub(crate) fn is_bus_id(s: &str) -> bool {
    s.contains(':')
        && s.contains('.')
        && s.chars().all(|c| c.is_ascii_hexdigit() || ":.".contains(c))
}

/// `00000000:01:00.0` (nvidia-smi) → `0000:01:00.0` (sysfs, lspci -D).
fn bus_id(s: &str) -> String {
    let s = s.to_ascii_lowercase();
    match s.split_once(':') {
        Some((dom, rest)) if dom.len() > 4 => format!("{}:{rest}", &dom[dom.len() - 4..]),
        _ => s,
    }
}

/// One Windows display adapter from WMI (`Win32_VideoController`).
#[derive(Debug, Clone, Default)]
pub struct WinAdapter {
    pub name: String,
    pub vendor: String,
    pub driver: String,
    pub pnp_id: String,
}

/// Windows adapters (#216): the ones WMI lists (present devices), with the
/// VRAM size from the display class registry key whose `MatchingDeviceId`
/// starts their `PNPDeviceID` (else whose `DriverDesc` is their name).
/// `regs`: (`DriverDesc`, `MatchingDeviceId`, `qwMemorySize`) per key.
pub fn windows_gpus(adapters: &[WinAdapter], regs: &[(String, String, Option<u64>)]) -> Vec<Gpu> {
    adapters
        .iter()
        .filter(|a| !a.name.trim().is_empty() && !not_a_gpu("", "", &a.name))
        .map(|a| {
            let pnp = a.pnp_id.to_ascii_lowercase();
            let reg = regs
                .iter()
                .find(|(_, m, _)| !m.is_empty() && pnp.starts_with(&m.to_ascii_lowercase()))
                .or_else(|| {
                    regs.iter()
                        .find(|(d, _, _)| d.eq_ignore_ascii_case(a.name.trim()))
                });
            let vendor = pnp
                .split_once("ven_")
                .and_then(|(_, r)| r.get(..4))
                .and_then(|v| vendor_name(&format!("0x{v}")))
                .map_or_else(|| a.vendor.trim().to_string(), str::to_string);
            Gpu {
                name: a.name.trim().to_string(),
                vendor,
                driver: a.driver.trim().to_string(),
                vram_bytes: reg.and_then(|r| r.2).filter(|&b| b > 0),
                ..Default::default()
            }
        })
        .collect()
}

/// The Graphics section's rows: each adapter of the daily tier with the
/// round's readings of the same card (same PCI address, else same name);
/// readings of a card the daily tier did not list are added as their own row.
pub fn graphics(adapters: &[Gpu], live: &[Gpu]) -> Vec<Gpu> {
    let mut out: Vec<Gpu> = adapters.to_vec();
    for l in live {
        let same = |g: &Gpu| {
            if !g.pci.is_empty() && !l.pci.is_empty() {
                g.pci == l.pci
            } else {
                !l.name.is_empty() && g.name.eq_ignore_ascii_case(&l.name)
            }
        };
        match out.iter_mut().find(|g| same(g)) {
            Some(g) => {
                if !l.name.is_empty() {
                    // nvidia-smi's name beats lspci's chip name.
                    g.name.clone_from(&l.name);
                }
                if !l.driver.is_empty() {
                    g.driver.clone_from(&l.driver);
                }
                if g.vendor.is_empty() {
                    g.vendor.clone_from(&l.vendor);
                }
                g.vram_bytes = l.vram_bytes.or(g.vram_bytes);
                g.vram_used_bytes = l.vram_used_bytes.or(g.vram_used_bytes);
                g.load_pct = l.load_pct.or(g.load_pct);
                g.power_w = l.power_w.or(g.power_w);
                g.power_limit_w = l.power_limit_w.or(g.power_limit_w);
            }
            None if !l.name.is_empty() => out.push(l.clone()),
            None => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn linux_adapters_from_sysfs_skip_bmc_and_virtual_ones() {
        let g = parse_gpuinfo(&lines(&[
            "0000:03:00.0|0x1002|0x73bf|amdgpu|17163091968|Advanced Micro Devices, Inc. [AMD/ATI] Navi 21 [Radeon RX 6800/6800 XT / 6900 XT] (rev c1)",
            "0000:01:00.0|0x10de|0x2482|nvidia||NVIDIA Corporation GA104 [GeForce RTX 3070 Ti] (rev a1)",
            "0000:00:02.0|0x8086|0x9a49|i915||",
            "0000:02:00.0|0x1a03|0x2000|ast||ASPEED Technology, Inc. ASPEED Graphics Family (rev 41)",
            "0000:00:01.0|0x1234|0x1111|bochs-drm||",
            "0000:00:02.0|0x1af4|0x1050|virtio-pci||Red Hat, Inc. Virtio 1.0 GPU (rev 01)",
        ]));
        assert_eq!(g.len(), 3);
        assert_eq!(g[0].vendor, "AMD");
        assert_eq!(g[0].vram_bytes, Some(17_163_091_968));
        assert!(g[0].name.contains("Navi 21"));
        assert_eq!(g[1].vram_bytes, None);
        assert_eq!(g[1].driver, "nvidia");
        assert_eq!(g[2].name, "Intel graphics 0x9a49");
    }

    #[test]
    fn macos_system_profiler() {
        let g = parse_gpuinfo(&lines(&[
            "Graphics/Displays:",
            "    Apple M2 Pro:",
            "      Chipset Model: Apple M2 Pro",
            "      Type: GPU",
            "      Bus: Built-In",
            "      Total Number of Cores: 19",
            "      Vendor: Apple (0x106b)",
            "      Metal Support: Metal 3",
            "      Displays:",
            "        Color LCD:",
            "          Display Type: Built-in Liquid Retina XDR Display",
            "          Resolution: 3024 x 1964 Retina",
            "    Intel UHD Graphics 630:",
            "      Chipset Model: Intel UHD Graphics 630",
            "      Vendor: Intel",
            "      VRAM (Dynamic, Max): 1536 MB",
            "    Radeon Pro 5500M:",
            "      Chipset Model: AMD Radeon Pro 5500M",
            "      Vendor: AMD (0x1002)",
            "      VRAM (Total): 8 GB",
        ]));
        assert_eq!(g.len(), 3);
        assert_eq!(
            (g[0].name.as_str(), g[0].vendor.as_str(), g[0].shared),
            ("Apple M2 Pro", "Apple", true)
        );
        assert_eq!(g[1].vram_bytes, Some(1536 << 20));
        assert!(g[1].shared);
        assert_eq!(g[2].vram_bytes, Some(8 << 30));
        assert!(!g[2].shared);
        assert_eq!(g[2].vendor, "AMD");
    }

    #[test]
    fn nvidia_extended_and_old_drivers() {
        let g = parse_nvidia_gpus(&lines(&[
            "0, NVIDIA GeForce RTX 3070 Ti, 40, 0, 49.50, 00000000:01:00.0, 610.88, 8192, 3653, 9, 310.00",
            "1, Quadro, P4000, 55, [N/A], 30.1, 00000000:02:00.0, 550.54.14, 8192, 0, 0, [N/A]",
            // #193 format (driver rejected a field): no adapter facts.
            "0, NVIDIA RTX A4000, 61, 41, 87.35",
        ]));
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].name, "NVIDIA GeForce RTX 3070 Ti");
        assert_eq!(g[0].pci, "0000:01:00.0");
        assert_eq!(g[0].driver, "610.88");
        assert_eq!(g[0].vram_bytes, Some(8 << 30));
        assert_eq!(g[0].vram_used_bytes, Some(3653 << 20));
        assert_eq!(g[0].load_pct, Some(9.0));
        assert_eq!(
            (g[0].power_w, g[0].power_limit_w),
            (Some(49.5), Some(310.0))
        );
        assert_eq!(g[1].name, "Quadro, P4000");
        assert_eq!(g[1].power_limit_w, None);
        // The sensors parser of #193 still reads the extended lines.
        let s = crate::parse::parse_nvidia(&lines(&[
            "0, NVIDIA GeForce RTX 3070 Ti, 40, 0, 49.50, 00000000:01:00.0, 610.88, 8192, 3653, 9, 310.00",
        ]));
        assert_eq!(s.len(), 3);
        assert!(s.iter().all(|s| s.label == "NVIDIA GeForce RTX 3070 Ti"));
        assert_eq!(s[0].value, 40.0);
        assert_eq!(s[2].value, 49.5);
    }

    #[test]
    fn amdgpu_load_joins_its_adapter() {
        let info = parse_gpuinfo(&lines(&[
            "0000:03:00.0|0x1002|0x73bf|amdgpu|17163091968|AMD Radeon RX 6800",
            "0000:01:00.0|0x10de|0x2482|nvidia||NVIDIA Corporation GA104",
        ]));
        let mut live = parse_gpuload(&lines(&["0000:03:00.0|1073741824|12", "0000:09:00.0||"]));
        live.extend(parse_nvidia_gpus(&lines(&[
            "0, NVIDIA GeForce RTX 3070 Ti, 40, 0, 49.50, 00000000:01:00.0, 610.88, 8192, 3653, 9, 310.00",
        ])));
        let rows = graphics(&info, &live);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].vram_used_bytes, Some(1 << 30));
        assert_eq!(rows[0].load_pct, Some(12.0));
        assert_eq!(rows[0].driver, "amdgpu");
        assert_eq!(rows[1].name, "NVIDIA GeForce RTX 3070 Ti");
        assert_eq!(rows[1].driver, "610.88");
        assert_eq!(rows[1].vram_bytes, Some(8 << 30));
        // No daily facts yet (or Windows): the readings are their own row.
        assert_eq!(graphics(&[], &live).len(), 1);
    }

    #[test]
    fn texts() {
        let g = Gpu {
            name: "GPU".into(),
            driver: "610.88".into(),
            vram_bytes: Some(8 << 30),
            vram_used_bytes: Some(2 << 30),
            load_pct: Some(9.4),
            power_w: Some(49.5),
            power_limit_w: Some(310.0),
            ..Default::default()
        };
        assert_eq!(g.used_text(), "2.0 GiB (25%)");
        assert_eq!(g.load_text(), "9%");
        assert_eq!(g.power_text(), "49.5 W / 310 W");
        assert!(g.summary().starts_with("GPU · driver 610.88 · VRAM "));
        let apple = Gpu {
            shared: true,
            ..Default::default()
        };
        assert_eq!(apple.vram_text(), "shared with system memory");
        assert_eq!(apple.summary(), " · VRAM shared with system memory");
    }

    #[test]
    fn windows_adapters_take_vram_from_the_registry() {
        let wmi = [
            WinAdapter {
                name: "NVIDIA GeForce RTX 3070 Ti".into(),
                vendor: "NVIDIA".into(),
                driver: "32.0.16.1088".into(),
                pnp_id: r"PCI\VEN_10DE&DEV_2482&SUBSYS_50521462&REV_A1\4&120963E7&0&0009".into(),
            },
            WinAdapter {
                name: "AMD Radeon(TM) Graphics".into(),
                vendor: "Advanced Micro Devices, Inc.".into(),
                driver: "32.0.21030.2001".into(),
                pnp_id: r"PCI\VEN_1002&DEV_164E&SUBSYS_7D761462&REV_C3\4&7734872&0&0041".into(),
            },
            WinAdapter {
                name: "Microsoft Basic Display Adapter".into(),
                ..Default::default()
            },
        ];
        let regs = [
            (
                "AMD Radeon(TM) Graphics".into(),
                r"pci\ven_1002&dev_164e&rev_c3".into(),
                Some(0x2000_0000),
            ),
            (
                "NVIDIA GeForce RTX 3070 Ti".into(),
                String::new(),
                Some(0x2_0000_0000),
            ),
        ];
        let g = windows_gpus(&wmi, &regs);
        assert_eq!(g.len(), 2);
        assert_eq!(
            (g[0].vendor.as_str(), g[0].vram_bytes),
            ("NVIDIA", Some(8 << 30))
        );
        assert_eq!(
            (g[1].vendor.as_str(), g[1].vram_bytes),
            ("AMD", Some(512 << 20))
        );
        // nvidia-smi's live row joins by name (WMI has no bus id).
        let live = parse_nvidia_gpus(&lines(&[
            "0, NVIDIA GeForce RTX 3070 Ti, 40, 0, 49.50, 00000000:01:00.0, 610.88, 8192, 3653, 9, 310.00",
        ]));
        let rows = graphics(&g, &live);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].load_pct, Some(9.0));
        assert_eq!(rows[1].load_pct, None);
    }
}
