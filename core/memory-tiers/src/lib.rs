//! Four-tier memory model. Each tier reports capacity and usage as
//! [`Metric`]s so the provenance of every number is explicit. Tiers are
//! *not* interchangeable: each carries its relative cost characteristics.

use serde::{Deserialize, Serialize};
use vram_types::{ActivityRates, Metric, SystemSnapshot};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TierId {
    PhysicalRam,
    CompressedRam,
    LocalStorage,
    Distributed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TierCharacteristics {
    /// Qualitative access-latency class (documentation, not a measurement).
    pub latency_class: String,
    pub cpu_cost: String,
    pub volatile: bool,
    pub notes: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TierStats {
    pub id: TierId,
    pub tier: u8,
    pub name: String,
    pub present: bool,
    /// Logical capacity of the tier (e.g. swap size, zram disksize).
    pub capacity_bytes: Metric<u64>,
    /// Bytes of data held in the tier (uncompressed size for compressed tiers).
    pub stored_bytes: Metric<u64>,
    /// Physical RAM consumed by the tier itself (compressed tiers only).
    pub ram_cost_bytes: Metric<u64>,
    pub compression_ratio: Metric<f64>,
    pub read_bytes_per_s: Metric<f64>,
    pub write_bytes_per_s: Metric<f64>,
    pub characteristics: TierCharacteristics,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TierReport {
    pub tiers: Vec<TierStats>,
    /// Physical RAM + swap capacity. Labelled "virtual", never "RAM".
    pub total_virtual_capacity_bytes: Metric<u64>,
}

fn sum<T, F: Fn(&T) -> u64>(v: &[T], f: F) -> u64 {
    v.iter().map(f).sum()
}

pub fn build(s: &SystemSnapshot, rates: Option<&ActivityRates>) -> TierReport {
    let m = &s.memory;
    let t0 = TierStats {
        id: TierId::PhysicalRam,
        tier: 0,
        name: "Physical RAM".into(),
        present: true,
        capacity_bytes: m.total_physical.clone(),
        stored_bytes: m.used.clone(),
        ram_cost_bytes: m.used.clone(),
        compression_ratio: Metric::unavailable("not applicable"),
        read_bytes_per_s: Metric::unavailable("per-tier RAM bandwidth is not exposed by the OS"),
        write_bytes_per_s: Metric::unavailable("per-tier RAM bandwidth is not exposed by the OS"),
        characteristics: TierCharacteristics {
            latency_class: "~100 ns".into(),
            cpu_cost: "none".into(),
            volatile: true,
            notes: "Only this tier is physical DRAM.".into(),
        },
    };

    // Tier 1: compressed RAM (zram devices + zswap pool).
    let (t1_present, cap1, stored1, cost1, ratio1) = match &s.compressed_devices {
        Metric::Measured {
            value: devs,
            source,
        } => {
            let present = !devs.is_empty();
            let orig = sum(devs, |d| d.orig_data_bytes);
            let used = sum(devs, |d| d.mem_used_bytes);
            let cap: u64 = devs.iter().filter_map(|d| d.disksize_bytes).sum();
            (
                present,
                if cap > 0 {
                    Metric::measured(cap, "zram disksize")
                } else {
                    Metric::unavailable("no sized compressed device")
                },
                Metric::measured(orig, source.clone()),
                Metric::measured(used, source.clone()),
                if used > 0 {
                    Metric::derived(orig as f64 / used as f64, "orig_data_size / mem_used_total")
                } else {
                    Metric::unavailable("no compressed data stored")
                },
            )
        }
        other => {
            let r = match other {
                Metric::Unavailable { reason } => reason.clone(),
                _ => "unexpected provenance".into(),
            };
            (
                false,
                Metric::unavailable(r.clone()),
                Metric::unavailable(r.clone()),
                Metric::unavailable(r.clone()),
                Metric::unavailable(r),
            )
        }
    };
    let t1 = TierStats {
        id: TierId::CompressedRam,
        tier: 1,
        name: "Compressed RAM".into(),
        present: t1_present,
        capacity_bytes: cap1,
        stored_bytes: stored1,
        ram_cost_bytes: cost1,
        compression_ratio: ratio1,
        read_bytes_per_s: Metric::unavailable("zram per-device I/O rates not yet sampled"),
        write_bytes_per_s: Metric::unavailable("zram per-device I/O rates not yet sampled"),
        characteristics: TierCharacteristics {
            latency_class: "~1-10 µs (decompression)".into(),
            cpu_cost: "compression/decompression CPU".into(),
            volatile: true,
            notes:
                "Consumes physical RAM; capacity gain equals the compression ratio net of overhead."
                    .into(),
        },
    };

    // Tier 2: storage-backed swap (non-zram swap devices).
    let (t2_present, cap2, used2) = match &s.swap_devices {
        Metric::Measured { value, .. } => {
            let disk: Vec<_> = value.iter().filter(|d| !d.is_compressed_ram).collect();
            (
                !disk.is_empty(),
                Metric::measured(
                    disk.iter().map(|d| d.size_bytes).sum::<u64>(),
                    "/proc/swaps (non-zram)",
                ),
                Metric::measured(
                    disk.iter().map(|d| d.used_bytes).sum::<u64>(),
                    "/proc/swaps (non-zram)",
                ),
            )
        }
        Metric::Unavailable { reason } => (
            false,
            Metric::unavailable(reason.clone()),
            Metric::unavailable(reason.clone()),
        ),
        _ => (
            false,
            Metric::unavailable("unexpected provenance"),
            Metric::unavailable("unexpected provenance"),
        ),
    };
    let rate = |v: Option<f64>, what: &str| match v {
        Some(x) => Metric::derived(
            x,
            format!("Δ{what} × page_size / Δt (all swap devices incl. zram)"),
        ),
        None => Metric::unavailable("needs two consecutive samples with /proc/vmstat"),
    };
    let t2 = TierStats {
        id: TierId::LocalStorage,
        tier: 2,
        name: "Local storage (swap)".into(),
        present: t2_present,
        capacity_bytes: cap2,
        stored_bytes: used2,
        ram_cost_bytes: Metric::unavailable("not applicable"),
        compression_ratio: Metric::unavailable("not applicable"),
        read_bytes_per_s: rate(rates.and_then(|r| r.swap_in_bytes_per_s), "pswpin"),
        write_bytes_per_s: rate(rates.and_then(|r| r.swap_out_bytes_per_s), "pswpout"),
        characteristics: TierCharacteristics {
            latency_class: "~10-100 µs (NVMe) to ~10 ms (HDD)".into(),
            cpu_cost: "low (I/O wait)".into(),
            volatile: false,
            notes: "Kernel swap. Orders of magnitude slower than RAM.".into(),
        },
    };

    let t3 = TierStats {
        id: TierId::Distributed,
        tier: 3,
        name: "Distributed (experimental)".into(),
        present: false,
        capacity_bytes: Metric::unavailable("not implemented"),
        stored_bytes: Metric::unavailable("not implemented"),
        ram_cost_bytes: Metric::unavailable("not implemented"),
        compression_ratio: Metric::unavailable("not implemented"),
        read_bytes_per_s: Metric::unavailable("not implemented"),
        write_bytes_per_s: Metric::unavailable("not implemented"),
        characteristics: TierCharacteristics {
            latency_class: "network RTT (~10 µs - ms)".into(),
            cpu_cost: "network + crypto".into(),
            volatile: true,
            notes: "Research track. Never equivalent to local RAM.".into(),
        },
    };

    let total_virtual = match (m.total_physical.get(), m.swap_total.get()) {
        (Some(a), Some(b)) => Metric::derived(a + b, "MemTotal + SwapTotal"),
        _ => Metric::unavailable("MemTotal or SwapTotal missing"),
    };
    TierReport {
        tiers: vec![t0, t1, t2, t3],
        total_virtual_capacity_bytes: total_virtual,
    }
}
