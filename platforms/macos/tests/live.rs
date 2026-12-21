//! Live checks against the real macOS kernel, cross-checked with the system's
//! own `sysctl` and `vm_stat` tools. Only compiled on macOS.
#![cfg(target_os = "macos")]

use std::process::Command;
use vram_platform_macos::MacosAdapter;
use vram_types::{PlatformAdapter, PressureLevel};

fn cmd(c: &str, args: &[&str]) -> String {
    String::from_utf8(Command::new(c).args(args).output().unwrap().stdout).unwrap()
}

fn vm_stat_pages(label: &str) -> u64 {
    let out = cmd("vm_stat", &[]);
    let line = out
        .lines()
        .find(|l| l.starts_with(label))
        .unwrap_or_else(|| panic!("{label} not in vm_stat"));
    line.rsplit(':')
        .next()
        .unwrap()
        .trim()
        .trim_end_matches('.')
        .parse()
        .unwrap()
}

#[test]
fn total_matches_sysctl() {
    let s = MacosAdapter.snapshot().unwrap();
    let memsize: u64 = cmd("sysctl", &["-n", "hw.memsize"]).trim().parse().unwrap();
    assert_eq!(s.memory.total_physical.get(), Some(memsize));
    let used = s.memory.used.get().unwrap();
    assert!(used > 0 && used <= memsize, "used {used} of {memsize}");
}

#[test]
fn page_size_and_compressor_match_vm_stat() {
    let h = MacosAdapter.host_info();
    let out = cmd("vm_stat", &[]);
    assert!(
        out.contains(&format!("page size of {} bytes", h.page_size)),
        "page size {} vs: {}",
        h.page_size,
        out.lines().next().unwrap()
    );
    let s = MacosAdapter.snapshot().unwrap();
    let ours = s.compressed_devices.value().unwrap()[0].mem_used_bytes / h.page_size;
    let theirs = vm_stat_pages("Pages occupied by compressor");
    // Sampled at slightly different moments; allow 5 % drift.
    let diff = ours.abs_diff(theirs) as f64;
    assert!(
        diff <= (theirs as f64 * 0.05).max(2000.0),
        "compressor pages: ours {ours}, vm_stat {theirs}"
    );
}

#[test]
fn swap_matches_sysctl() {
    let s = MacosAdapter.snapshot().unwrap();
    let out = cmd("sysctl", &["-n", "vm.swapusage"]);
    // e.g. "total = 2048.00M  used = 1037.75M  free = 1010.25M  (encrypted)"
    let total_m: f64 = out
        .split("total = ")
        .nth(1)
        .unwrap()
        .split('M')
        .next()
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let ours = s.memory.swap_total.get().unwrap() as f64 / 1048576.0;
    assert!(
        (ours - total_m).abs() < 1.0,
        "swap total ours {ours} MiB vs sysctl {total_m} MiB"
    );
}

#[test]
fn pressure_level_present() {
    let s = MacosAdapter.snapshot().unwrap();
    let l = s
        .pressure
        .os_level
        .get()
        .expect("kern.memorystatus_vm_pressure_level");
    assert!(matches!(
        l,
        PressureLevel::None | PressureLevel::High | PressureLevel::Critical
    ));
    assert!(MacosAdapter.capabilities().is_available("memory.pressure"));
}
