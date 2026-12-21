//! Linux platform adapter.
//!
//! Strictly read-only: it reads procfs/sysfs and never writes system
//! configuration. All paths are resolved against a configurable root so the
//! parsers can be tested against fixture trees.

pub mod parse;
pub mod zram_plan;

use parse::*;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use vram_types::*;

pub struct LinuxAdapter {
    root: PathBuf,
    page_size: u64,
}

impl Default for LinuxAdapter {
    fn default() -> Self {
        Self::with_root("/")
    }
}

fn read(path: &Path) -> Result<String, PlatformError> {
    std::fs::read_to_string(path).map_err(|source| PlatformError::Io {
        path: path.display().to_string(),
        source,
    })
}

fn system_page_size() -> u64 {
    // SAFETY: sysconf is always safe to call.
    let v = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    if v > 0 {
        v as u64
    } else {
        4096
    }
}

impl LinuxAdapter {
    pub fn with_root(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            page_size: system_page_size(),
        }
    }
    fn p(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    fn zram_devices(&self) -> Result<Vec<CompressedDevice>, PlatformError> {
        let dir = self.p("sys/block");
        let mut out = Vec::new();
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(source) => {
                return Err(PlatformError::Io {
                    path: dir.display().to_string(),
                    source,
                })
            }
        };
        let mut names: Vec<String> = entries
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("zram"))
            .collect();
        names.sort();
        for name in names {
            let base = dir.join(&name);
            let disksize = read(&base.join("disksize"))
                .ok()
                .and_then(|s| s.trim().parse::<u64>().ok());
            if disksize == Some(0) {
                continue; // allocated but unconfigured device
            }
            let mm = match read(&base.join("mm_stat")) {
                Ok(s) => parse_zram_mm_stat(&s)?,
                Err(e) => {
                    tracing::debug!(device = %name, error = %e, "zram mm_stat unreadable");
                    continue;
                }
            };
            let algorithm = read(&base.join("comp_algorithm"))
                .ok()
                .and_then(|s| parse_selected_bracket(&s));
            out.push(CompressedDevice {
                name: name.clone(),
                backend: "zram".into(),
                algorithm,
                disksize_bytes: disksize,
                orig_data_bytes: mm.orig_data_size,
                compr_data_bytes: mm.compr_data_size,
                mem_used_bytes: mm.mem_used_total,
                mem_limit_bytes: (mm.mem_limit > 0).then_some(mm.mem_limit),
                same_pages: Some(mm.same_pages),
            });
        }
        Ok(out)
    }

    fn zswap_device(&self, mi: &MemInfo) -> Option<CompressedDevice> {
        let pool = mi.get("Zswap")?;
        let stored = mi.get("Zswapped")?;
        let algorithm = read(&self.p("sys/module/zswap/parameters/compressor"))
            .ok()
            .map(|s| s.trim().to_string());
        Some(CompressedDevice {
            name: "zswap".into(),
            backend: "zswap".into(),
            algorithm,
            disksize_bytes: None,
            orig_data_bytes: stored,
            compr_data_bytes: pool,
            mem_used_bytes: pool,
            mem_limit_bytes: None,
            same_pages: None,
        })
    }

    fn zswap_enabled(&self) -> Option<bool> {
        read(&self.p("sys/module/zswap/parameters/enabled"))
            .ok()
            .map(|s| matches!(s.trim(), "Y" | "1"))
    }

    pub fn swappiness(&self) -> Option<u32> {
        read(&self.p("proc/sys/vm/swappiness"))
            .ok()
            .and_then(|s| s.trim().parse().ok())
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

const MI: &str = "/proc/meminfo";
const LINUX_OS_LEVEL: &str = "Linux reports PSI percentages instead of a discrete level";

impl PlatformAdapter for LinuxAdapter {
    fn platform(&self) -> &'static str {
        "linux"
    }

    fn snapshot(&self) -> Result<SystemSnapshot, PlatformError> {
        let mi = parse_meminfo(&read(&self.p("proc/meminfo"))?)?;
        let m = |k: &str| match mi.get(k) {
            Some(v) => Metric::measured(v, format!("{MI}:{k}")),
            None => Metric::unavailable(format!("{k} not present in {MI}")),
        };
        let total = mi.get("MemTotal");
        let avail = mi.get("MemAvailable");
        let used = match (total, avail) {
            (Some(t), Some(a)) => Metric::derived(t.saturating_sub(a), "MemTotal - MemAvailable"),
            _ => Metric::unavailable("MemTotal or MemAvailable missing"),
        };
        let swap_used = match (mi.get("SwapTotal"), mi.get("SwapFree")) {
            (Some(t), Some(f)) => Metric::derived(t.saturating_sub(f), "SwapTotal - SwapFree"),
            _ => Metric::unavailable("SwapTotal or SwapFree missing"),
        };
        let memory = MemoryStats {
            total_physical: m("MemTotal"),
            available: m("MemAvailable"),
            free: m("MemFree"),
            used,
            buffers: m("Buffers"),
            cached: m("Cached"),
            swap_total: m("SwapTotal"),
            swap_free: m("SwapFree"),
            swap_used,
            committed: m("Committed_AS"),
            commit_limit: m("CommitLimit"),
        };

        let psi_path = self.p("proc/pressure/memory");
        let pressure = match std::fs::read_to_string(&psi_path) {
            Ok(s) => match parse_psi(&s) {
                Ok((some, full)) => PressureStats {
                    some: Metric::measured(some, "/proc/pressure/memory:some"),
                    full: match full {
                        Some(f) => Metric::measured(f, "/proc/pressure/memory:full"),
                        None => Metric::unavailable("kernel does not report PSI full for memory"),
                    },
                    os_level: Metric::unavailable(LINUX_OS_LEVEL),
                },
                Err(e) => PressureStats {
                    some: Metric::unavailable(e.to_string()),
                    full: Metric::unavailable(e.to_string()),
                    os_level: Metric::unavailable(LINUX_OS_LEVEL),
                },
            },
            Err(e) => {
                let r = format!(
                    "PSI unavailable ({e}); requires Linux >= 4.20 with CONFIG_PSI and psi enabled"
                );
                PressureStats {
                    some: Metric::unavailable(r.clone()),
                    full: Metric::unavailable(r),
                    os_level: Metric::unavailable(LINUX_OS_LEVEL),
                }
            }
        };

        let swap_devices = match read(&self.p("proc/swaps")).and_then(|s| parse_swaps(&s)) {
            Ok(v) => Metric::measured(v, "/proc/swaps"),
            Err(e) => Metric::unavailable(e.to_string()),
        };

        let mut compressed = Vec::new();
        let mut comp_err = None;
        match self.zram_devices() {
            Ok(v) => compressed.extend(v),
            Err(e) => comp_err = Some(e.to_string()),
        }
        // zswap fields exist in /proc/meminfo even when zswap is disabled;
        // report the pool only if enabled or still holding pages.
        if let Some(z) = self.zswap_device(&mi) {
            if self.zswap_enabled() == Some(true) || z.orig_data_bytes > 0 {
                compressed.push(z);
            }
        }
        let compressed_devices = match comp_err {
            Some(e) if compressed.is_empty() => Metric::unavailable(e),
            _ => Metric::measured(compressed, "/sys/block/zram*/mm_stat, /proc/meminfo:Zswap"),
        };

        let counters = match read(&self.p("proc/vmstat")) {
            Ok(s) => {
                let mut c = parse_vmstat(&s);
                c.page_size = self.page_size;
                Metric::measured(c, "/proc/vmstat")
            }
            Err(e) => Metric::unavailable(e.to_string()),
        };

        Ok(SystemSnapshot {
            timestamp_ms: now_ms(),
            memory,
            pressure,
            swap_devices,
            compressed_devices,
            counters,
        })
    }

    fn capabilities(&self) -> CapabilityReport {
        use CapabilityStatus::*;
        // SAFETY: geteuid has no preconditions.
        let privileged = unsafe { libc::geteuid() } == 0;
        let mut caps = Vec::new();
        let readable = |rel: &str| std::fs::read_to_string(self.p(rel)).is_ok();

        caps.push(Capability::new(
            "memory.stats",
            "Physical memory statistics",
            if readable("proc/meminfo") {
                Available
            } else {
                Unsupported
            },
            "/proc/meminfo",
        ));
        let psi = self.p("proc/pressure/memory");
        caps.push(match std::fs::read_to_string(&psi) {
            Ok(_) => Capability::new(
                "memory.pressure",
                "Memory pressure (PSI)",
                Available,
                "/proc/pressure/memory",
            ),
            Err(e) if psi.exists() => Capability::new(
                "memory.pressure",
                "Memory pressure (PSI)",
                NotPresent,
                format!("PSI file exists but is not readable ({e}); boot with psi=1"),
            ),
            Err(_) => Capability::new(
                "memory.pressure",
                "Memory pressure (PSI)",
                Unsupported,
                "kernel lacks CONFIG_PSI (Linux >= 4.20 required)",
            ),
        });
        caps.push(Capability::new(
            "swap.monitor",
            "Swap device monitoring",
            if readable("proc/swaps") {
                Available
            } else {
                Unsupported
            },
            "/proc/swaps",
        ));
        caps.push(Capability::new(
            "paging.activity",
            "Paging activity (swap-in/out, major faults)",
            if readable("proc/vmstat") {
                Available
            } else {
                Unsupported
            },
            "/proc/vmstat pswpin/pswpout/pgmajfault",
        ));
        let zram = self.zram_devices().unwrap_or_default();
        let zram_loaded =
            self.p("sys/class/zram-control").exists() || self.p("sys/module/zram").exists();
        caps.push(if !zram.is_empty() {
            Capability::new(
                "compressed.zram.monitor",
                "zram monitoring",
                Available,
                format!("{} configured device(s)", zram.len()),
            )
        } else if zram_loaded {
            Capability::new(
                "compressed.zram.monitor",
                "zram monitoring",
                NotPresent,
                "zram module loaded but no device configured",
            )
        } else {
            Capability::new(
                "compressed.zram.monitor",
                "zram monitoring",
                NotPresent,
                "zram module not loaded (modprobe zram requires root)",
            )
        });
        let mi = read(&self.p("proc/meminfo"))
            .ok()
            .and_then(|s| parse_meminfo(&s).ok());
        let has_zswap_field = mi
            .as_ref()
            .map(|m| m.get("Zswap").is_some())
            .unwrap_or(false);
        caps.push(match (has_zswap_field, self.zswap_enabled()) {
            (true, Some(true)) => Capability::new(
                "compressed.zswap.monitor",
                "zswap monitoring",
                Available,
                "enabled",
            ),
            (true, _) => Capability::new(
                "compressed.zswap.monitor",
                "zswap monitoring",
                NotPresent,
                "zswap compiled in but disabled",
            ),
            (false, _) => Capability::new(
                "compressed.zswap.monitor",
                "zswap monitoring",
                Unsupported,
                "kernel does not report Zswap in /proc/meminfo",
            ),
        });
        caps.push(Capability::new(
            "compressed.configure",
            "Configure zram / swap",
            NotImplemented,
            if privileged {
                "V-RAM generates a reviewable plan with rollback (`vramd zram-plan`); it never applies system changes automatically"
            } else {
                "requires root; V-RAM only generates a reviewable plan with rollback (`vramd zram-plan`)"
            },
        ));
        caps.push(Capability::new(
            "compression.userspace",
            "Userspace compression engine (LZ4, Zstd)",
            Available,
            "in-process, budgeted",
        ));
        caps.push(Capability::new(
            "process.cpu",
            "V-RAM CPU accounting",
            Available,
            "clock_gettime(CLOCK_PROCESS_CPUTIME_ID)",
        ));
        caps.push(Capability::new(
            "tier.distributed",
            "Distributed memory tier",
            NotImplemented,
            "experimental research track, not started",
        ));

        CapabilityReport {
            platform: "linux".into(),
            privileged,
            capabilities: caps,
        }
    }

    fn host_info(&self) -> HostInfo {
        let kernel = read(&self.p("proc/sys/kernel/osrelease"))
            .ok()
            .map(|s| s.trim().to_string());
        let cpu_model = read(&self.p("proc/cpuinfo")).ok().and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("model name"))
                .and_then(|l| l.split_once(':'))
                .map(|(_, v)| v.trim().to_string())
        });
        let hostname = read(&self.p("proc/sys/kernel/hostname"))
            .ok()
            .map(|s| s.trim().to_string());
        HostInfo {
            os: "linux".into(),
            kernel,
            cpu_model,
            logical_cpus: std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1),
            page_size: self.page_size,
            hostname,
        }
    }
}
