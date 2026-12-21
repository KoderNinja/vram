//! Runs the adapter against a synthetic procfs/sysfs tree and against the
//! live host.
use std::fs;
use vram_platform_linux::LinuxAdapter;
use vram_types::{CapabilityStatus, PlatformAdapter};

fn write(root: &std::path::Path, rel: &str, content: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, content).unwrap();
}

#[test]
fn fixture_with_zram_swap_and_psi() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    write(r, "proc/meminfo", "MemTotal: 8000000 kB\nMemFree: 1000000 kB\nMemAvailable: 3000000 kB\nBuffers: 10 kB\nCached: 20 kB\nSwapTotal: 4000000 kB\nSwapFree: 3000000 kB\nCommitted_AS: 9000000 kB\nCommitLimit: 8000000 kB\nZswap: 0 kB\nZswapped: 0 kB\n");
    write(r, "proc/pressure/memory", "some avg10=12.50 avg60=5.00 avg300=1.00 total=100\nfull avg10=3.00 avg60=1.00 avg300=0.10 total=50\n");
    write(
        r,
        "proc/swaps",
        "Filename Type Size Used Priority\n/dev/zram0 partition 4000000 1000000 100\n",
    );
    write(
        r,
        "proc/vmstat",
        "pswpin 10\npswpout 20\npgmajfault 30\npgfault 40\n",
    );
    write(r, "sys/block/zram0/disksize", "4096000000\n");
    write(
        r,
        "sys/block/zram0/mm_stat",
        "1000000000 250000000 260000000 0 300000000 1000 0 0 0\n",
    );
    write(
        r,
        "sys/block/zram0/comp_algorithm",
        "lzo lzo-rle lz4 [zstd]\n",
    );
    write(r, "sys/block/zram1/disksize", "0\n");
    write(r, "sys/block/vda/size", "1\n");
    write(r, "sys/module/zswap/parameters/enabled", "N\n");

    let a = LinuxAdapter::with_root(r);
    let s = a.snapshot().unwrap();
    assert_eq!(s.memory.total_physical.get(), Some(8000000 * 1024));
    assert_eq!(s.memory.used.get(), Some(5000000 * 1024));
    assert_eq!(s.memory.swap_used.get(), Some(1000000 * 1024));
    assert_eq!(s.pressure.some.get().unwrap().avg10, 12.5);
    let devs = s.compressed_devices.value().unwrap();
    let z = devs.iter().find(|d| d.name == "zram0").unwrap();
    assert_eq!(z.algorithm.as_deref(), Some("zstd"));
    assert_eq!(z.orig_data_bytes, 1_000_000_000);
    assert!(
        !devs.iter().any(|d| d.name == "zram1"),
        "unconfigured zram device must be skipped"
    );
    assert_eq!(s.counters.get().unwrap().pswpout, Some(20));

    let caps = a.capabilities();
    assert!(caps.is_available("memory.pressure"));
    assert!(caps.is_available("compressed.zram.monitor"));
    assert_eq!(
        caps.status_of("compressed.zswap.monitor"),
        Some(CapabilityStatus::NotPresent)
    );
    assert_eq!(
        caps.status_of("tier.distributed"),
        Some(CapabilityStatus::NotImplemented)
    );
}

#[test]
fn fixture_without_psi_reports_unavailable() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    write(r, "proc/meminfo", "MemTotal: 1000 kB\nMemFree: 500 kB\n");
    fs::create_dir_all(r.join("sys/block")).unwrap();
    let a = LinuxAdapter::with_root(r);
    let s = a.snapshot().unwrap();
    assert!(!s.pressure.some.is_available());
    assert!(!s.memory.available.is_available());
    assert!(
        !s.memory.used.is_available(),
        "used must not be fabricated without MemAvailable"
    );
    assert!(!s.swap_devices.is_available());
    assert_eq!(
        a.capabilities().status_of("memory.pressure"),
        Some(CapabilityStatus::Unsupported)
    );
}

#[test]
fn missing_meminfo_is_an_error_not_zeros() {
    let d = tempfile::tempdir().unwrap();
    assert!(LinuxAdapter::with_root(d.path()).snapshot().is_err());
}

#[cfg(target_os = "linux")]
#[test]
fn live_host_snapshot_matches_proc() {
    let a = LinuxAdapter::default();
    let s = a.snapshot().unwrap();
    let raw = fs::read_to_string("/proc/meminfo").unwrap();
    let total_kb: u64 = raw
        .lines()
        .find(|l| l.starts_with("MemTotal:"))
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(s.memory.total_physical.get(), Some(total_kb * 1024));
    let used = s.memory.used.get().unwrap();
    assert!(used <= total_kb * 1024);
    let _ = a.capabilities();
    assert!(a.host_info().logical_cpus >= 1);
}

#[test]
fn disabled_empty_zswap_is_not_reported_as_a_device() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    write(
        r,
        "proc/meminfo",
        "MemTotal: 1000 kB\nMemAvailable: 500 kB\nZswap: 0 kB\nZswapped: 0 kB\n",
    );
    write(r, "sys/module/zswap/parameters/enabled", "N\n");
    fs::create_dir_all(r.join("sys/block")).unwrap();
    let s = LinuxAdapter::with_root(r).snapshot().unwrap();
    assert!(s.compressed_devices.value().unwrap().is_empty());
    write(r, "sys/module/zswap/parameters/enabled", "Y\n");
    let s = LinuxAdapter::with_root(r).snapshot().unwrap();
    assert_eq!(s.compressed_devices.value().unwrap().len(), 1);
}
