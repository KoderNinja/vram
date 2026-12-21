use crate::Metric;
use serde::{Deserialize, Serialize};

/// Physical and virtual memory figures, in bytes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryStats {
    pub total_physical: Metric<u64>,
    pub available: Metric<u64>,
    pub free: Metric<u64>,
    /// `total_physical - available`.
    pub used: Metric<u64>,
    pub buffers: Metric<u64>,
    pub cached: Metric<u64>,
    pub swap_total: Metric<u64>,
    pub swap_free: Metric<u64>,
    pub swap_used: Metric<u64>,
    /// Kernel-reported committed address space (not resident memory).
    pub committed: Metric<u64>,
    /// Kernel commit limit (depends on overcommit policy).
    pub commit_limit: Metric<u64>,
}

/// One line of Linux PSI (`some` or `full`), or an equivalent elsewhere.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct PsiLine {
    /// Percent of wall time stalled, 10 s window.
    pub avg10: f64,
    pub avg60: f64,
    pub avg300: f64,
    /// Total stall time in microseconds since boot.
    pub total_us: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PressureLevel {
    None,
    Low,
    Medium,
    High,
    Critical,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PressureStats {
    /// At least one task stalled on memory.
    pub some: Metric<PsiLine>,
    /// All non-idle tasks stalled on memory simultaneously.
    pub full: Metric<PsiLine>,
    /// Pressure level reported directly by the OS (e.g. macOS
    /// `kern.memorystatus_vm_pressure_level`). Linux reports PSI instead.
    #[serde(default = "default_os_level")]
    pub os_level: Metric<PressureLevel>,
}

fn default_os_level() -> Metric<PressureLevel> {
    Metric::unavailable("not reported by this platform")
}

/// A configured swap area (file, partition, or zram device).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SwapDevice {
    pub name: String,
    pub kind: String,
    pub size_bytes: u64,
    pub used_bytes: u64,
    pub priority: i32,
    /// True for compressed-RAM-backed swap (zram).
    pub is_compressed_ram: bool,
}

/// A compressed-RAM device or pool (zram device, zswap pool, ...).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompressedDevice {
    pub name: String,
    pub backend: String,
    pub algorithm: Option<String>,
    /// Configured logical capacity (bytes), if applicable.
    pub disksize_bytes: Option<u64>,
    /// Uncompressed bytes stored.
    pub orig_data_bytes: u64,
    /// Compressed bytes stored.
    pub compr_data_bytes: u64,
    /// Physical RAM consumed including allocator overhead.
    pub mem_used_bytes: u64,
    pub mem_limit_bytes: Option<u64>,
    pub same_pages: Option<u64>,
}

impl CompressedDevice {
    /// Effective ratio `orig / mem_used` (accounts for allocator overhead).
    pub fn effective_ratio(&self) -> Option<f64> {
        if self.mem_used_bytes == 0 {
            None
        } else {
            Some(self.orig_data_bytes as f64 / self.mem_used_bytes as f64)
        }
    }
}

/// Cumulative kernel VM counters (monotonic since boot).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct VmCounters {
    pub pswpin: Option<u64>,
    pub pswpout: Option<u64>,
    pub pgmajfault: Option<u64>,
    pub pgfault: Option<u64>,
    pub page_size: u64,
}

/// One point-in-time observation from a platform adapter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemSnapshot {
    /// Unix time in milliseconds.
    pub timestamp_ms: u64,
    pub memory: MemoryStats,
    pub pressure: PressureStats,
    pub swap_devices: Metric<Vec<SwapDevice>>,
    pub compressed_devices: Metric<Vec<CompressedDevice>>,
    pub counters: Metric<VmCounters>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HostInfo {
    pub os: String,
    pub kernel: Option<String>,
    pub cpu_model: Option<String>,
    pub logical_cpus: usize,
    pub page_size: u64,
    pub hostname: Option<String>,
}

/// Rates computed from two consecutive snapshots.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct ActivityRates {
    pub interval_s: f64,
    pub swap_in_bytes_per_s: Option<f64>,
    pub swap_out_bytes_per_s: Option<f64>,
    pub major_faults_per_s: Option<f64>,
}

impl ActivityRates {
    pub fn between(prev: &VmCounters, cur: &VmCounters, interval_s: f64) -> Self {
        fn rate(a: Option<u64>, b: Option<u64>, mult: f64, dt: f64) -> Option<f64> {
            match (a, b) {
                // Counters can reset (e.g. container restore); treat as no data.
                (Some(a), Some(b)) if b >= a && dt > 0.0 => Some((b - a) as f64 * mult / dt),
                _ => None,
            }
        }
        let ps = cur.page_size as f64;
        Self {
            interval_s,
            swap_in_bytes_per_s: rate(prev.pswpin, cur.pswpin, ps, interval_s),
            swap_out_bytes_per_s: rate(prev.pswpout, cur.pswpout, ps, interval_s),
            major_faults_per_s: rate(prev.pgmajfault, cur.pgmajfault, 1.0, interval_s),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_handle_counter_reset() {
        let a = VmCounters {
            pswpin: Some(100),
            pswpout: Some(10),
            pgmajfault: Some(5),
            pgfault: None,
            page_size: 4096,
        };
        let b = VmCounters {
            pswpin: Some(50),
            pswpout: Some(20),
            pgmajfault: Some(7),
            pgfault: None,
            page_size: 4096,
        };
        let r = ActivityRates::between(&a, &b, 2.0);
        assert_eq!(r.swap_in_bytes_per_s, None);
        assert_eq!(r.swap_out_bytes_per_s, Some(10.0 * 4096.0 / 2.0));
        assert_eq!(r.major_faults_per_s, Some(1.0));
    }

    #[test]
    fn effective_ratio() {
        let d = CompressedDevice {
            name: "zram0".into(),
            backend: "zram".into(),
            algorithm: None,
            disksize_bytes: None,
            orig_data_bytes: 300,
            compr_data_bytes: 90,
            mem_used_bytes: 100,
            mem_limit_bytes: None,
            same_pages: None,
        };
        assert_eq!(d.effective_ratio(), Some(3.0));
    }
}
