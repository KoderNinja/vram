//! Platform-independent mapping from raw macOS counters to V-RAM's model.

use vram_types::*;

/// Raw values read from the kernel. Page counts are in units of `page_size`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RawMacStats {
    pub memsize: u64,
    pub page_size: u64,
    pub free_count: u64,
    pub active_count: u64,
    pub inactive_count: u64,
    pub wire_count: u64,
    pub speculative_count: u64,
    pub purgeable_count: u64,
    pub external_page_count: u64,
    pub internal_page_count: u64,
    pub compressor_page_count: u64,
    pub total_uncompressed_pages_in_compressor: u64,
    pub faults: u64,
    pub pageins: u64,
    pub pageouts: u64,
    pub swapins: u64,
    pub swapouts: u64,
    /// `vm.swapusage`; `None` if the sysctl failed.
    pub swap: Option<SwapUsage>,
    /// `kern.memorystatus_vm_pressure_level`; `None` if unavailable.
    pub pressure_level: Option<i32>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SwapUsage {
    pub total: u64,
    pub avail: u64,
    pub used: u64,
    pub encrypted: bool,
}

const VM: &str = "host_statistics64(HOST_VM_INFO64)";

/// Map the kernel's dispatch memory-pressure level to V-RAM levels.
/// 1 = normal, 2 = warning, 4 = critical (see `<sys/event.h>` NOTE_MEMORYSTATUS_PRESSURE_*).
pub fn map_pressure_level(v: i32) -> Option<PressureLevel> {
    match v {
        1 => Some(PressureLevel::None),
        2 => Some(PressureLevel::High),
        4 => Some(PressureLevel::Critical),
        _ => None,
    }
}

/// "Memory Used" as Activity Monitor defines it: app memory
/// (internal − purgeable) + wired + compressed.
pub fn used_pages(r: &RawMacStats) -> u64 {
    r.internal_page_count.saturating_sub(r.purgeable_count) + r.wire_count + r.compressor_page_count
}

pub fn build_snapshot(r: &RawMacStats, timestamp_ms: u64) -> SystemSnapshot {
    let ps = r.page_size;
    let pages = |n: u64, f: &str| Metric::measured(n * ps, format!("{VM}:{f} × page_size"));
    let total = r.memsize;
    let used = (used_pages(r) * ps).min(total);
    let memory = MemoryStats {
        total_physical: Metric::measured(total, "sysctl hw.memsize"),
        available: Metric::derived(
            total - used,
            "hw.memsize − (internal − purgeable + wired + compressor) pages (macOS has no MemAvailable)",
        ),
        free: pages(r.free_count, "free_count"),
        used: Metric::derived(used, "(internal − purgeable + wired + compressor) pages, as Activity Monitor 'Memory Used'"),
        buffers: Metric::unavailable("macOS does not report a buffers figure"),
        cached: pages(r.external_page_count, "external_page_count (file-backed)"),
        swap_total: match r.swap {
            Some(s) => Metric::measured(s.total, "sysctl vm.swapusage:total"),
            None => Metric::unavailable("sysctl vm.swapusage failed"),
        },
        swap_free: match r.swap {
            Some(s) => Metric::measured(s.avail, "sysctl vm.swapusage:avail"),
            None => Metric::unavailable("sysctl vm.swapusage failed"),
        },
        swap_used: match r.swap {
            Some(s) => Metric::measured(s.used, "sysctl vm.swapusage:used"),
            None => Metric::unavailable("sysctl vm.swapusage failed"),
        },
        committed: Metric::unavailable("macOS does not expose a commit charge"),
        commit_limit: Metric::unavailable("macOS does not expose a commit limit"),
    };

    let no_psi = "macOS has no PSI stall percentages; see os_level";
    let pressure = PressureStats {
        some: Metric::unavailable(no_psi),
        full: Metric::unavailable(no_psi),
        os_level: match r.pressure_level.and_then(map_pressure_level) {
            Some(l) => Metric::measured(l, "sysctl kern.memorystatus_vm_pressure_level"),
            None => Metric::unavailable("kern.memorystatus_vm_pressure_level unavailable"),
        },
    };

    let swap_devices = match r.swap {
        // macOS creates/deletes /private/var/vm/swapfile* dynamically; only totals are exposed.
        Some(s) => Metric::measured(
            vec![SwapDevice {
                name: "dynamic swap files (/private/var/vm)".into(),
                kind: if s.encrypted {
                    "file (encrypted)".into()
                } else {
                    "file".into()
                },
                size_bytes: s.total,
                used_bytes: s.used,
                priority: 0,
                is_compressed_ram: false,
            }],
            "sysctl vm.swapusage",
        ),
        None => Metric::unavailable("sysctl vm.swapusage failed"),
    };

    let compressed_devices = Metric::measured(
        vec![CompressedDevice {
            name: "macos-compressor".into(),
            backend: "macos-compressor".into(),
            algorithm: None, // WKdm / LZ4 chosen by the kernel; not exposed
            disksize_bytes: None,
            orig_data_bytes: r.total_uncompressed_pages_in_compressor * ps,
            compr_data_bytes: r.compressor_page_count * ps,
            mem_used_bytes: r.compressor_page_count * ps,
            mem_limit_bytes: None,
            same_pages: None,
        }],
        format!("{VM}:total_uncompressed_pages_in_compressor, compressor_page_count"),
    );

    let counters = Metric::measured(
        VmCounters {
            pswpin: Some(r.swapins),
            pswpout: Some(r.swapouts),
            // `pageins` includes file reads, so it is not a major-fault count.
            pgmajfault: None,
            pgfault: Some(r.faults),
            page_size: ps,
        },
        format!("{VM}:swapins, swapouts, faults"),
    );

    SystemSnapshot {
        timestamp_ms,
        memory,
        pressure,
        swap_devices,
        compressed_devices,
        counters,
    }
}

pub fn capabilities(raw: Option<&RawMacStats>, privileged: bool) -> CapabilityReport {
    use CapabilityStatus::*;
    let ok = raw.is_some();
    let st = |b: bool| if b { Available } else { Unsupported };
    let caps = vec![
        Capability::new("memory.stats", "Physical memory statistics", st(ok), "hw.memsize + host_statistics64"),
        Capability::new(
            "memory.pressure",
            "Memory pressure (OS level)",
            st(raw.and_then(|r| r.pressure_level).and_then(map_pressure_level).is_some()),
            "kern.memorystatus_vm_pressure_level (normal / warning / critical); no PSI percentages on macOS",
        ),
        Capability::new("swap.monitor", "Swap monitoring", st(raw.and_then(|r| r.swap).is_some()), "sysctl vm.swapusage (totals only)"),
        Capability::new("paging.activity", "Paging activity (swap-in/out, faults)", st(ok), "host_statistics64 swapins/swapouts/faults; no major-fault counter"),
        Capability::new("compressed.macos.monitor", "macOS memory compressor monitoring", st(ok), "compressor_page_count, total_uncompressed_pages_in_compressor"),
        Capability::new(
            "compressed.configure",
            "Configure compression / swap",
            Unsupported,
            "macOS manages its compressor and swap itself; there is no supported configuration API. V-RAM is monitoring and advisory only on macOS.",
        ),
        Capability::new("compression.userspace", "Userspace compression engine (LZ4, Zstd)", Available, "in-process, budgeted"),
        Capability::new("process.cpu", "V-RAM CPU accounting", Available, "clock_gettime(CLOCK_PROCESS_CPUTIME_ID)"),
        Capability::new("tier.distributed", "Distributed memory tier", NotImplemented, "experimental research track, not started"),
    ];
    CapabilityReport {
        platform: "macos".into(),
        privileged,
        capabilities: caps,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Values shaped like an 8 GiB Apple Silicon Mac (16 KiB pages).
    fn sample() -> RawMacStats {
        RawMacStats {
            memsize: 8 << 30,
            page_size: 16384,
            free_count: 20_000,
            active_count: 150_000,
            inactive_count: 140_000,
            wire_count: 100_000,
            speculative_count: 5_000,
            purgeable_count: 10_000,
            external_page_count: 120_000,
            internal_page_count: 200_000,
            compressor_page_count: 50_000,
            total_uncompressed_pages_in_compressor: 150_000,
            faults: 1_000_000,
            pageins: 5000,
            pageouts: 10,
            swapins: 100,
            swapouts: 200,
            swap: Some(SwapUsage {
                total: 2 << 30,
                avail: 1 << 30,
                used: 1 << 30,
                encrypted: true,
            }),
            pressure_level: Some(2),
        }
    }

    #[test]
    fn maps_memory_like_activity_monitor() {
        let s = build_snapshot(&sample(), 1);
        let used = (200_000 - 10_000 + 100_000 + 50_000) * 16384u64;
        assert_eq!(s.memory.used.get(), Some(used));
        assert_eq!(s.memory.available.get(), Some((8u64 << 30) - used));
        assert_eq!(s.memory.total_physical.get(), Some(8 << 30));
        assert!(matches!(s.memory.used, Metric::Derived { .. }));
        assert!(
            !s.memory.buffers.is_available(),
            "no fabricated buffers value"
        );
        assert!(!s.memory.committed.is_available());
    }

    #[test]
    fn compressor_and_swap() {
        let s = build_snapshot(&sample(), 1);
        let c = &s.compressed_devices.value().unwrap()[0];
        assert_eq!(c.orig_data_bytes, 150_000 * 16384);
        assert_eq!(c.mem_used_bytes, 50_000 * 16384);
        assert_eq!(c.effective_ratio(), Some(3.0));
        assert_eq!(s.memory.swap_used.get(), Some(1 << 30));
        assert_eq!(s.swap_devices.value().unwrap()[0].kind, "file (encrypted)");
        let k = s.counters.get().unwrap();
        assert_eq!(
            (k.pswpin, k.pswpout, k.pgmajfault),
            (Some(100), Some(200), None)
        );
    }

    #[test]
    fn pressure_level_mapping_and_no_psi() {
        let s = build_snapshot(&sample(), 1);
        assert_eq!(s.pressure.os_level.get(), Some(PressureLevel::High));
        assert!(!s.pressure.some.is_available() && !s.pressure.full.is_available());
        assert_eq!(map_pressure_level(1), Some(PressureLevel::None));
        assert_eq!(map_pressure_level(4), Some(PressureLevel::Critical));
        assert_eq!(map_pressure_level(3), None);
        let mut r = sample();
        r.pressure_level = None;
        assert!(!build_snapshot(&r, 1).pressure.os_level.is_available());
    }

    #[test]
    fn swap_failure_is_unavailable_not_zero() {
        let mut r = sample();
        r.swap = None;
        let s = build_snapshot(&r, 1);
        assert!(!s.memory.swap_total.is_available());
        assert!(!s.swap_devices.is_available());
    }

    #[test]
    fn used_never_exceeds_total() {
        let mut r = sample();
        r.internal_page_count = u32::MAX as u64;
        let s = build_snapshot(&r, 1);
        assert_eq!(s.memory.used.get(), Some(8 << 30));
        assert_eq!(s.memory.available.get(), Some(0));
    }

    #[test]
    fn capabilities_are_honest() {
        let c = capabilities(Some(&sample()), false);
        assert!(c.is_available("memory.pressure"));
        assert_eq!(
            c.status_of("compressed.configure"),
            Some(CapabilityStatus::Unsupported)
        );
        let c = capabilities(None, false);
        assert_eq!(
            c.status_of("memory.stats"),
            Some(CapabilityStatus::Unsupported)
        );
    }
}
