//! Read-only system page: power profile, zram, swappiness, memory, battery and thermals from sysfs/procfs.
//! This module only ever opens files for reading. System knobs are changed by the fleet's surface-tuning data,
//! never from here.

use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    /// The running Linux host (`/`).
    Host,
    /// `FACET_SYSROOT`: a directory laid out like `/` (development and screenshots). The page says so.
    Fixture(PathBuf),
    /// Not Linux: there is no sysfs/procfs to read.
    Unavailable,
}

pub fn source(is_linux: bool, sysroot_override: Option<String>) -> Source {
    match sysroot_override {
        Some(p) if !p.is_empty() => Source::Fixture(PathBuf::from(p)),
        _ if is_linux => Source::Host,
        _ => Source::Unavailable,
    }
}

impl Source {
    pub fn root(&self) -> Option<PathBuf> {
        match self {
            Source::Host => Some(PathBuf::from("/")),
            Source::Fixture(p) => Some(p.clone()),
            Source::Unavailable => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Memory {
    pub total_kb: u64,
    pub available_kb: u64,
    pub swap_total_kb: u64,
    pub swap_free_kb: u64,
}

impl Memory {
    pub fn used_kb(&self) -> u64 {
        self.total_kb.saturating_sub(self.available_kb)
    }
    pub fn used_fraction(&self) -> f32 {
        if self.total_kb == 0 { 0.0 } else { self.used_kb() as f32 / self.total_kb as f32 }
    }
    pub fn swap_used_kb(&self) -> u64 {
        self.swap_total_kb.saturating_sub(self.swap_free_kb)
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Zram {
    pub name: String,
    pub disksize_bytes: u64,
    /// Uncompressed size of the data stored.
    pub orig_bytes: u64,
    /// RAM the device actually uses, with allocator overhead.
    pub mem_used_bytes: u64,
    pub algorithm: Option<String>,
}

impl Zram {
    pub fn ratio(&self) -> Option<f64> {
        (self.mem_used_bytes > 0 && self.orig_bytes > 0).then(|| self.orig_bytes as f64 / self.mem_used_bytes as f64)
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Battery {
    pub name: String,
    pub capacity_pct: Option<u32>,
    pub status: Option<String>,
    /// Positive magnitude; `status` says whether it is charging or discharging.
    pub power_w: Option<f64>,
    pub energy_now_wh: Option<f64>,
    pub energy_full_wh: Option<f64>,
    pub energy_design_wh: Option<f64>,
    pub cycle_count: Option<u32>,
}

impl Battery {
    /// Full charge today as a share of the design capacity.
    pub fn health_pct(&self) -> Option<f64> {
        match (self.energy_full_wh, self.energy_design_wh) {
            (Some(full), Some(design)) if design > 0.0 => Some(100.0 * full / design),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Thermal {
    pub zone: String,
    pub kind: String,
    pub temp_c: f64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SystemInfo {
    pub power_profile: Option<String>,
    pub power_profile_choices: Vec<String>,
    pub swappiness: Option<u32>,
    pub memory: Option<Memory>,
    pub zram: Vec<Zram>,
    pub batteries: Vec<Battery>,
    pub thermals: Vec<Thermal>,
}

fn read_trim(p: PathBuf) -> Option<String> {
    fs::read_to_string(p).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn read_num<T: std::str::FromStr>(p: PathBuf) -> Option<T> {
    read_trim(p)?.parse().ok()
}

/// Names of the entries in `dir` that start with `prefix`, in natural order (zram2 before zram10).
fn entries(dir: &Path, prefix: &str) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with(prefix)).collect())
        .unwrap_or_default();
    v.sort_by_key(|n| (n[prefix.len()..].parse::<u32>().unwrap_or(u32::MAX), n.clone()));
    v
}

pub fn parse_meminfo(text: &str) -> Option<Memory> {
    let get = |key: &str| -> Option<u64> {
        text.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix(':')?.split_whitespace().next()?.parse().ok())
    };
    Some(Memory {
        total_kb: get("MemTotal")?,
        available_kb: get("MemAvailable")?,
        swap_total_kb: get("SwapTotal").unwrap_or(0),
        swap_free_kb: get("SwapFree").unwrap_or(0),
    })
}

/// zram `mm_stat`: orig_data_size compr_data_size mem_used_total ... (bytes). Returns (orig, mem_used).
pub fn parse_mm_stat(text: &str) -> Option<(u64, u64)> {
    let mut it = text.split_whitespace().map(|x| x.parse::<u64>().ok());
    let orig = it.next()??;
    let _compr = it.next()??;
    let mem_used = it.next()??;
    Some((orig, mem_used))
}

/// The selected entry of a sysfs choice list like `lzo lz4 [zstd]`.
pub fn parse_selected(text: &str) -> Option<String> {
    text.split_whitespace().find_map(|w| w.strip_prefix('[')?.strip_suffix(']').map(str::to_string))
}

fn read_battery(dir: &Path, name: &str) -> Battery {
    let f = |file: &str| dir.join(file);
    let micro = |file: &str| read_num::<f64>(f(file)).map(|v| v / 1e6);
    // Most firmware reports energy (µWh, µW). Some report charge (µAh, µA): convert with the pack voltage.
    let volts = micro("voltage_now");
    let wh = |energy: &str, charge: &str| micro(energy).or_else(|| Some(micro(charge)? * volts?));
    Battery {
        name: name.to_string(),
        capacity_pct: read_num(f("capacity")),
        status: read_trim(f("status")),
        power_w: micro("power_now").or_else(|| Some(micro("current_now")? * volts?)).map(f64::abs),
        energy_now_wh: wh("energy_now", "charge_now"),
        energy_full_wh: wh("energy_full", "charge_full"),
        energy_design_wh: wh("energy_full_design", "charge_full_design"),
        cycle_count: read_num::<u32>(f("cycle_count")).filter(|c| *c > 0),
    }
}

/// Reads everything under `root` (`/` on the host). Anything absent is simply left out.
pub fn read(root: &Path) -> SystemInfo {
    let sys = |p: &str| root.join(p);
    let block = sys("sys/block");
    let zram = entries(&block, "zram")
        .into_iter()
        .filter_map(|name| {
            let d = block.join(&name);
            let disksize_bytes = read_num::<u64>(d.join("disksize"))?;
            let (orig_bytes, mem_used_bytes) = read_trim(d.join("mm_stat")).and_then(|t| parse_mm_stat(&t)).unwrap_or((0, 0));
            let algorithm = read_trim(d.join("comp_algorithm")).and_then(|t| parse_selected(&t));
            Some(Zram { name, disksize_bytes, orig_bytes, mem_used_bytes, algorithm })
        })
        .filter(|z| z.disksize_bytes > 0)
        .collect();
    let supply = sys("sys/class/power_supply");
    let batteries = entries(&supply, "")
        .into_iter()
        .filter(|name| read_trim(supply.join(name).join("type")).as_deref() == Some("Battery"))
        .map(|name| read_battery(&supply.join(&name), &name))
        .collect();
    let thermal = sys("sys/class/thermal");
    let thermals = entries(&thermal, "thermal_zone")
        .into_iter()
        .filter_map(|zone| {
            let d = thermal.join(&zone);
            let milli = read_num::<f64>(d.join("temp"))?;
            Some(Thermal { kind: read_trim(d.join("type")).unwrap_or_else(|| zone.clone()), zone, temp_c: milli / 1000.0 })
        })
        .collect();
    SystemInfo {
        power_profile: read_trim(sys("sys/firmware/acpi/platform_profile")),
        power_profile_choices: read_trim(sys("sys/firmware/acpi/platform_profile_choices"))
            .map(|t| t.split_whitespace().map(str::to_string).collect())
            .unwrap_or_default(),
        swappiness: read_num(sys("proc/sys/vm/swappiness")),
        memory: read_trim(sys("proc/meminfo")).and_then(|t| parse_meminfo(&t)),
        zram,
        batteries,
        thermals,
    }
}

pub fn fmt_bytes(bytes: u64) -> String {
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.1} GiB", b / GIB)
    } else {
        format!("{:.0} MiB", b / MIB)
    }
}

pub fn fmt_kb(kb: u64) -> String {
    fmt_bytes(kb * 1024)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/sysroot")
    }

    #[test]
    fn source_selection() {
        assert_eq!(source(true, None), Source::Host);
        assert_eq!(source(false, None), Source::Unavailable);
        assert_eq!(source(false, Some(String::new())), Source::Unavailable);
        assert_eq!(source(false, Some("/x".into())), Source::Fixture(PathBuf::from("/x")));
        assert_eq!(Source::Unavailable.root(), None);
        assert_eq!(Source::Host.root(), Some(PathBuf::from("/")));
    }

    #[test]
    fn reads_the_fixture_tree() {
        let s = read(&fixture());
        assert_eq!(s.power_profile.as_deref(), Some("balanced"));
        assert_eq!(s.power_profile_choices, vec!["low-power", "balanced", "performance"]);
        assert_eq!(s.swappiness, Some(180));
        let m = s.memory.clone().unwrap();
        assert_eq!((m.total_kb, m.available_kb), (7_985_324, 3_412_776));
        assert_eq!(m.swap_used_kb(), 7_985_148 - 6_611_196);
        assert!((m.used_fraction() - 0.5726).abs() < 0.001);
        assert_eq!(s.zram.len(), 1);
        let z = &s.zram[0];
        assert_eq!((z.name.as_str(), z.algorithm.as_deref()), ("zram0", Some("zstd")));
        assert_eq!(z.disksize_bytes, 8_176_795_648);
        assert!((z.ratio().unwrap() - 3.67).abs() < 0.01);
        assert_eq!(s.batteries.len(), 1, "the AC adapter is not a battery");
        let b = &s.batteries[0];
        assert_eq!((b.name.as_str(), b.capacity_pct, b.status.as_deref()), ("BAT1", Some(76), Some("Discharging")));
        assert!((b.power_w.unwrap() - 7.412).abs() < 1e-9);
        assert!((b.energy_full_wh.unwrap() - 38.21).abs() < 1e-9);
        assert!((b.health_pct().unwrap() - 84.44).abs() < 0.01);
        assert_eq!(b.cycle_count, Some(412));
        let t: Vec<(&str, f64)> = s.thermals.iter().map(|t| (t.kind.as_str(), t.temp_c)).collect();
        assert_eq!(t, vec![("acpitz", 47.0), ("x86_pkg_temp", 52.5), ("iwlwifi_1", 44.0)]);
    }

    #[test]
    fn an_empty_root_reads_as_nothing_not_as_an_error() {
        let d = std::env::temp_dir().join(format!("facet-app-test-{}-emptyroot", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        assert_eq!(read(&d), SystemInfo::default());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn parsers() {
        assert_eq!(parse_selected("lzo lzo-rle lz4 [zstd] deflate").as_deref(), Some("zstd"));
        assert_eq!(parse_selected("none"), None);
        assert_eq!(parse_mm_stat("100 20 30 0 40 0 0 0 0"), Some((100, 30)));
        assert_eq!(parse_mm_stat("garbage"), None);
        assert_eq!(parse_meminfo("MemTotal: 10 kB\nMemFree: 1 kB\n"), None, "MemAvailable is required");
        let m = parse_meminfo("MemTotal:  100 kB\nMemAvailable:  25 kB\n").unwrap();
        assert_eq!((m.used_kb(), m.swap_total_kb), (75, 0));
        assert_eq!(fmt_bytes(8_176_795_648), "7.6 GiB");
        assert_eq!(fmt_kb(512 * 1024), "512 MiB");
    }

    #[test]
    fn a_battery_that_reports_charge_is_converted_with_its_voltage() {
        let d = std::env::temp_dir().join(format!("facet-app-test-{}-charge", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        for (f, v) in [("voltage_now", "7500000"), ("charge_now", "2000000"), ("charge_full", "4000000"), ("current_now", "-1000000"), ("cycle_count", "0")] {
            fs::write(d.join(f), v).unwrap();
        }
        let b = read_battery(&d, "BAT0");
        assert_eq!((b.energy_now_wh, b.energy_full_wh, b.power_w), (Some(15.0), Some(30.0), Some(7.5)));
        assert_eq!((b.cycle_count, b.health_pct()), (None, None));
        fs::remove_dir_all(&d).unwrap();
    }
}
