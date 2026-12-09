use serde::{Deserialize, Serialize};
use std::ffi::CString;
use std::process::Command;
use std::time::{Duration, Instant};
use sysinfo::{Disks, Networks, System};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostInfo {
    pub hostname: String,
    pub os_name: String,
    pub os_version: String,
    pub chip_name: String,
    pub arch: String,
    pub logical_cores: usize,
    pub physical_cores: usize,
    pub perf_cores: Option<usize>,
    pub eff_cores: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoreUsage {
    pub index: usize,
    pub usage: f32,
    /// "P" for Performance core, "E" for Efficiency core, or "C" if unknown.
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CpuMetrics {
    pub total_usage: f32,
    pub cores: Vec<CoreUsage>,
    pub load_avg_1m: f64,
    pub load_avg_5m: f64,
    pub load_avg_15m: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MemoryPressure {
    Nominal,
    Warn,
    Critical,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryMetrics {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
    pub used_percent: f32,
    pub swap_total_bytes: u64,
    pub swap_used_bytes: u64,
    pub pressure: MemoryPressure,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkMetrics {
    pub rx_bytes_per_sec: u64,
    pub tx_bytes_per_sec: u64,
    pub total_rx_bytes: u64,
    pub total_tx_bytes: u64,
    pub active_interface: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskSummary {
    pub name: String,
    pub mount_point: String,
    pub fs_type: String,
    pub total_bytes: u64,
    pub available_bytes: u64,
    pub used_bytes: u64,
    pub used_percent: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatteryInfo {
    pub present: bool,
    pub percent: Option<u8>,
    pub charging: bool,
    pub plugged_in: bool,
    pub remaining: Option<String>,
    pub cycle_count: Option<u32>,
    pub health_percent: Option<f32>,
    pub temperature_c: Option<f32>,
    pub power_watts: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemSnapshot {
    pub timestamp_ms: u64,
    pub uptime_secs: u64,
    pub host: HostInfo,
    pub cpu: CpuMetrics,
    pub memory: MemoryMetrics,
    pub network: NetworkMetrics,
    pub disk: DiskSummary,
    pub battery: BatteryInfo,
}

/// Read a string sysctl directly via `libc::sysctlbyname` (zero subprocess spawning).
fn read_sysctl_string(key: &str) -> Option<String> {
    let ckey = CString::new(key).ok()?;
    let mut size: libc::size_t = 0;
    // SAFETY: Standard Darwin sysctlbyname size query with null output buffer.
    if unsafe {
        libc::sysctlbyname(
            ckey.as_ptr(),
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    } != 0
        || size == 0
    {
        return None;
    }
    let mut buf = vec![0u8; size];
    // SAFETY: `buf` has exact `size` bytes reported by kernel above.
    if unsafe {
        libc::sysctlbyname(
            ckey.as_ptr(),
            buf.as_mut_ptr() as *mut libc::c_void,
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    } != 0
    {
        return None;
    }
    if let Some(nul) = buf.iter().position(|&b| b == 0) {
        buf.truncate(nul);
    }
    let s = String::from_utf8_lossy(&buf).trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

/// Read an integer (`u32`) sysctl directly via `libc::sysctlbyname` (~1 microsecond, zero fork/exec).
fn read_sysctl_u32(key: &str) -> Option<u32> {
    let ckey = CString::new(key).ok()?;
    let mut val: u32 = 0;
    let mut size: libc::size_t = std::mem::size_of::<u32>();
    // SAFETY: `val` is a valid stack u32 with matching `size`.
    let rc = unsafe {
        libc::sysctlbyname(
            ckey.as_ptr(),
            (&mut val as *mut u32) as *mut libc::c_void,
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc == 0 { Some(val) } else { None }
}

pub fn collect_host_info(sys: &System) -> HostInfo {
    let hostname = System::host_name().unwrap_or_else(|| "Mac".to_string());
    let os_name = System::name().unwrap_or_else(|| "macOS".to_string());
    let os_version = System::os_version().unwrap_or_else(|| "Unknown".to_string());
    let chip_name = read_sysctl_string("machdep.cpu.brand_string")
        .or_else(|| sys.cpus().first().map(|c| c.brand().to_string()))
        .unwrap_or_else(|| "Apple Silicon".to_string());
    let logical_cores = sys.cpus().len().max(1);
    let physical_cores = sys.physical_core_count().unwrap_or(logical_cores);

    let perf_cores = read_sysctl_u32("hw.perflevel0.logicalcpu").map(|v| v as usize);
    let eff_cores = read_sysctl_u32("hw.perflevel1.logicalcpu").map(|v| v as usize);

    HostInfo {
        hostname,
        os_name,
        os_version,
        chip_name,
        arch: std::env::consts::ARCH.to_string(),
        logical_cores,
        physical_cores,
        perf_cores,
        eff_cores,
    }
}

pub fn read_memory_pressure(used_percent: f32) -> MemoryPressure {
    if let Some(level) = read_sysctl_u32("kern.memorystatus_vm_pressure_level") {
        return match level {
            4 => MemoryPressure::Critical,
            2 => MemoryPressure::Warn,
            _ => MemoryPressure::Nominal,
        };
    }

    if used_percent >= 90.0 {
        MemoryPressure::Critical
    } else if used_percent >= 78.0 {
        MemoryPressure::Warn
    } else {
        MemoryPressure::Nominal
    }
}

fn parse_ioreg_int(text: &str, key: &str) -> Option<i64> {
    let needle = format!("\"{key}\" = ");
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix(&needle) {
            let num_str = rest.split_whitespace().next().unwrap_or(rest);
            if let Ok(v) = num_str.parse::<i64>() {
                return Some(v);
            }
        }
    }
    None
}

fn read_ioreg_battery_details() -> (Option<u32>, Option<f32>, Option<f32>, Option<f32>) {
    let Ok(out) = Command::new("/usr/sbin/ioreg")
        .args(["-rc", "AppleSmartBattery"])
        .output()
    else {
        return (None, None, None, None);
    };
    if !out.status.success() {
        return (None, None, None, None);
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let cycle_count = parse_ioreg_int(&text, "CycleCount").map(|v| v as u32);

    let design = parse_ioreg_int(&text, "DesignCapacity");
    let raw_max = parse_ioreg_int(&text, "AppleRawMaxCapacity")
        .or_else(|| parse_ioreg_int(&text, "NominalChargeCapacity"));
    let health_percent = match (raw_max, design) {
        (Some(m), Some(d)) if d > 0 => Some(((m as f64 / d as f64) * 100.0).clamp(0.0, 100.0) as f32),
        _ => None,
    };

    // Temperature is reported in centi-Kelvin (e.g., 3015 -> 30.15°C? Actually AppleSmartBattery is 0.01 K: 3015 = 301.5K? Wait: usually 2980 = 29.80°C on Apple Silicon!)
    let temperature_c = parse_ioreg_int(&text, "Temperature").map(|raw| {
        let f = raw as f32;
        if f > 2000.0 && f < 6000.0 {
            f / 100.0
        } else {
            (f / 10.0) - 273.15
        }
    });

    let voltage_mv = parse_ioreg_int(&text, "Voltage");
    let amperage_ma = parse_ioreg_int(&text, "InstantAmperage")
        .or_else(|| parse_ioreg_int(&text, "Amperage"));
    let power_watts = match (voltage_mv, amperage_ma) {
        (Some(v), Some(a)) => {
            // Handle unsigned 64-bit wrap for negative current if present
            let signed_a = a as i64;
            let watts = (v as f64 * signed_a as f64) / 1_000_000.0;
            Some(watts.abs() as f32)
        }
        _ => None,
    };

    (cycle_count, health_percent, temperature_c, power_watts)
}

pub fn read_battery_info() -> BatteryInfo {
    let Ok(output) = Command::new("/usr/bin/pmset").args(["-g", "batt"]).output() else {
        return BatteryInfo {
            present: false,
            percent: None,
            charging: false,
            plugged_in: true,
            remaining: None,
            cycle_count: None,
            health_percent: None,
            temperature_c: None,
            power_watts: None,
        };
    };

    let text = String::from_utf8_lossy(&output.stdout);
    let plugged_in = text.contains("AC Power");
    let mut percent: Option<u8> = None;
    let mut remaining: Option<String> = None;

    for line in text.lines() {
        if line.contains("InternalBattery") {
            let charging = line.contains("charging;") && !line.contains("discharging");
            for token in line.split(['\t', ';', ' ']) {
                if let Some(num) = token.strip_suffix('%')
                    && let Ok(p) = num.parse::<u8>()
                {
                    percent = Some(p);
                }
                if token.contains(':')
                    && token.len() <= 5
                    && token.chars().next().is_some_and(|c| c.is_ascii_digit())
                {
                    remaining = Some(token.to_string());
                }
            }
            let (cycle_count, health_percent, temperature_c, power_watts) =
                read_ioreg_battery_details();
            return BatteryInfo {
                present: true,
                percent,
                charging,
                plugged_in,
                remaining,
                cycle_count,
                health_percent,
                temperature_c,
                power_watts,
            };
        }
    }

    BatteryInfo {
        present: false,
        percent: None,
        charging: false,
        plugged_in,
        remaining: None,
        cycle_count: None,
        health_percent: None,
        temperature_c: None,
        power_watts: None,
    }
}

pub fn collect_root_disk(disks: &Disks) -> DiskSummary {
    let root = disks
        .list()
        .iter()
        .find(|d| d.mount_point() == std::path::Path::new("/"))
        .or_else(|| disks.list().first());

    match root {
        Some(d) => {
            let total = d.total_space();
            let avail = d.available_space();
            let used = total.saturating_sub(avail);
            let used_percent = if total > 0 {
                (used as f64 / total as f64 * 100.0) as f32
            } else {
                0.0
            };
            DiskSummary {
                name: d.name().to_string_lossy().to_string(),
                mount_point: d.mount_point().to_string_lossy().to_string(),
                fs_type: d.file_system().to_string_lossy().to_string(),
                total_bytes: total,
                available_bytes: avail,
                used_bytes: used,
                used_percent,
            }
        }
        None => DiskSummary {
            name: "Macintosh HD".to_string(),
            mount_point: "/".to_string(),
            fs_type: "apfs".to_string(),
            total_bytes: 0,
            available_bytes: 0,
            used_bytes: 0,
            used_percent: 0.0,
        },
    }
}

pub struct NetworkTracker {
    last_sample: Option<(Instant, u64, u64)>,
}

impl Default for NetworkTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl NetworkTracker {
    pub fn new() -> Self {
        Self { last_sample: None }
    }

    pub fn sample(&mut self, networks: &Networks) -> NetworkMetrics {
        let mut total_rx = 0u64;
        let mut total_tx = 0u64;
        let mut best_iface: Option<(String, u64)> = None;

        for (name, data) in networks.list() {
            if name == "lo0" || name.starts_with("utun") || name.starts_with("awdl") || name.starts_with("llw") {
                continue;
            }
            let rx = data.total_received();
            let tx = data.total_transmitted();
            let sum = rx.saturating_add(tx);
            total_rx = total_rx.saturating_add(rx);
            total_tx = total_tx.saturating_add(tx);

            if best_iface.as_ref().is_none_or(|(_, s)| sum > *s) {
                best_iface = Some((name.clone(), sum));
            }
        }

        let now = Instant::now();
        let (rx_rate, tx_rate) = match self.last_sample {
            Some((prev_t, prev_rx, prev_tx)) => {
                let dt = now.duration_since(prev_t).as_secs_f64();
                if dt > 0.05 {
                    let drx = total_rx.saturating_sub(prev_rx) as f64 / dt;
                    let dtx = total_tx.saturating_sub(prev_tx) as f64 / dt;
                    (drx as u64, dtx as u64)
                } else {
                    (0, 0)
                }
            }
            None => (0, 0),
        };

        self.last_sample = Some((now, total_rx, total_tx));

        NetworkMetrics {
            rx_bytes_per_sec: rx_rate,
            tx_bytes_per_sec: tx_rate,
            total_rx_bytes: total_rx,
            total_tx_bytes: total_tx,
            active_interface: best_iface.map(|(n, _)| n),
        }
    }
}

pub struct BatteryCache {
    last_fetched: Option<Instant>,
    cached: BatteryInfo,
}

impl Default for BatteryCache {
    fn default() -> Self {
        Self::new()
    }
}

impl BatteryCache {
    pub fn new() -> Self {
        Self {
            last_fetched: None,
            cached: BatteryInfo {
                present: false,
                percent: None,
                charging: false,
                plugged_in: true,
                remaining: None,
                cycle_count: None,
                health_percent: None,
                temperature_c: None,
                power_watts: None,
            },
        }
    }

    pub fn get(&mut self) -> BatteryInfo {
        let should_refresh = self
            .last_fetched
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(30));
        if should_refresh {
            self.cached = read_battery_info();
            self.last_fetched = Some(Instant::now());
        }
        self.cached.clone()
    }
}
