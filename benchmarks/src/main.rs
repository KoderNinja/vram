//! `vram-bench`: runs the benchmark suites and writes a JSON report plus a
//! Markdown summary. Records hardware/OS so results are comparable.

use clap::Parser;
use serde::Serialize;
use std::path::PathBuf;
use std::time::Instant;
use vram_compression::bench::{run_suite, BenchConfig, BenchReport, Percentiles};

#[derive(Parser)]
#[command(about = "V-RAM benchmark runner")]
struct Args {
    /// Output directory for report.json / report.md
    #[arg(long, default_value = "benchmarks/results")]
    out: PathBuf,
    /// Small, fast configuration (CI smoke test)
    #[arg(long)]
    quick: bool,
    /// Blocks per dataset (default 1024 x 4 KiB = 4 MiB)
    #[arg(long)]
    blocks: Option<usize>,
    #[arg(long)]
    iterations: Option<usize>,
}

#[derive(Serialize)]
struct Environment {
    os: String,
    kernel: Option<String>,
    cpu_model: Option<String>,
    logical_cpus: usize,
    physical_ram_bytes: Option<u64>,
    swap_total_bytes: Option<u64>,
    rustc: String,
    profile: &'static str,
    timestamp_unix: u64,
    note: &'static str,
}

#[derive(Serialize)]
struct LatencyBench {
    name: String,
    iterations: usize,
    latency_ns: Percentiles,
}

#[derive(Serialize)]
struct AllocBench {
    bytes: usize,
    runs: usize,
    /// Allocate + touch every page; median MB/s.
    alloc_touch_mb_s: f64,
}

#[derive(Serialize)]
struct Report {
    environment: Environment,
    compression: BenchReport,
    accounting_overhead: Option<LatencyBench>,
    allocation: AllocBench,
}

#[cfg(target_os = "linux")]
fn native() -> Option<Box<dyn vram_types::PlatformAdapter>> {
    Some(Box::new(vram_platform_linux::LinuxAdapter::default()))
}
#[cfg(target_os = "macos")]
fn native() -> Option<Box<dyn vram_types::PlatformAdapter>> {
    Some(Box::new(vram_platform_macos::MacosAdapter))
}
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn native() -> Option<Box<dyn vram_types::PlatformAdapter>> {
    None
}

fn environment() -> Environment {
    let (kernel, cpu, ram, swap) = match native() {
        Some(a) => {
            let h = a.host_info();
            let s = a.snapshot().ok();
            (
                h.kernel,
                h.cpu_model,
                s.as_ref().and_then(|s| s.memory.total_physical.get()),
                s.as_ref().and_then(|s| s.memory.swap_total.get()),
            )
        }
        None => (None, None, None, None),
    };
    let rustc = std::process::Command::new("rustc")
        .arg("--version")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "unknown".into());
    Environment {
        os: std::env::consts::OS.into(),
        kernel,
        cpu_model: cpu,
        logical_cpus: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
        physical_ram_bytes: ram,
        swap_total_bytes: swap,
        rustc,
        profile: if cfg!(debug_assertions) { "debug (numbers not representative)" } else { "release" },
        timestamp_unix: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
        note: "Single-threaded; synthetic seeded data (see core/compression/src/datagen.rs). Storage type is not detected automatically.",
    }
}

fn accounting_overhead(iterations: usize) -> Option<LatencyBench> {
    let a = native()?;
    let mut v = Vec::with_capacity(iterations);
    for _ in 0..iterations {
        let t = Instant::now();
        a.snapshot().ok()?;
        v.push(t.elapsed().as_nanos() as f64);
    }
    Some(LatencyBench {
        name: format!("{} adapter snapshot (one full sample)", a.platform()),
        iterations,
        latency_ns: Percentiles::from_samples(&mut v),
    })
}

fn allocation(bytes: usize, runs: usize) -> AllocBench {
    let mut mbs = Vec::new();
    for _ in 0..runs {
        let t = Instant::now();
        let mut v: Vec<u8> = Vec::with_capacity(bytes);
        // Touch one byte per page to force the kernel to back it with RAM.
        // SAFETY: capacity is `bytes`; we write within it and set_len after.
        unsafe {
            let p = v.as_mut_ptr();
            let mut i = 0;
            while i < bytes {
                p.add(i).write_volatile(1);
                i += 4096;
            }
            v.set_len(0);
        }
        std::hint::black_box(&v);
        drop(v);
        mbs.push(bytes as f64 / t.elapsed().as_secs_f64() / 1e6);
    }
    mbs.sort_by(|a, b| a.total_cmp(b));
    AllocBench {
        bytes,
        runs,
        alloc_touch_mb_s: mbs[mbs.len() / 2],
    }
}

fn fmt_md(r: &Report) -> String {
    let e = &r.environment;
    let mut s = String::new();
    s += "# V-RAM benchmark report\n\n";
    s += &format!(
        "- OS: {} {}\n- CPU: {} ({} logical)\n- RAM: {} MiB, swap: {} MiB\n- {}; build: {}\n- {}\n\n",
        e.os,
        e.kernel.as_deref().unwrap_or("?"),
        e.cpu_model.as_deref().unwrap_or("?"),
        e.logical_cpus,
        e.physical_ram_bytes.map(|b| (b >> 20).to_string()).unwrap_or("?".into()),
        e.swap_total_bytes.map(|b| (b >> 20).to_string()).unwrap_or("?".into()),
        e.rustc,
        e.profile,
        e.note
    );
    let c = &r.compression.config;
    s += &format!(
        "## Compression ({} x {} B blocks, {} iterations, seed {:#x})\n\n",
        c.blocks, c.block_size, c.iterations, c.seed
    );
    s += "| data | codec | codec ratio | effective ratio | raw % | comp MB/s | decomp MB/s | comp p50/p99 ns | decomp p50/p99 ns | CPU ns/B (c/d) | verified |\n";
    s += "|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|\n";
    for x in &r.compression.results {
        s += &format!(
            "| {:?} | {} | {:.2} | {:.2} | {:.0} | {:.0} | {:.0} | {:.0}/{:.0} | {:.0}/{:.0} | {}/{} | {} |\n",
            x.data,
            x.codec,
            x.codec_ratio,
            x.effective_ratio,
            x.raw_fallback_fraction * 100.0,
            x.compress_mb_s,
            x.decompress_mb_s,
            x.compress_latency_ns.p50,
            x.compress_latency_ns.p99,
            x.decompress_latency_ns.p50,
            x.decompress_latency_ns.p99,
            x.compress_cpu_ns_per_byte.map(|v| format!("{v:.2}")).unwrap_or("n/a".into()),
            x.decompress_cpu_ns_per_byte.map(|v| format!("{v:.2}")).unwrap_or("n/a".into()),
            if x.integrity_verified { "yes" } else { "NO" }
        );
    }
    if let Some(a) = &r.accounting_overhead {
        s += &format!(
            "\n## Accounting overhead\n\n{} over {} runs: p50 {:.1} µs, p95 {:.1} µs, p99 {:.1} µs, max {:.1} µs\n",
            a.name,
            a.iterations,
            a.latency_ns.p50 / 1e3,
            a.latency_ns.p95 / 1e3,
            a.latency_ns.p99 / 1e3,
            a.latency_ns.max / 1e3
        );
    }
    s += &format!(
        "\n## Allocation\n\nAllocate + touch {} MiB (median of {}): {:.0} MB/s\n",
        r.allocation.bytes >> 20,
        r.allocation.runs,
        r.allocation.alloc_touch_mb_s
    );
    s
}

fn main() {
    let a = Args::parse();
    let mut cfg = if a.quick {
        BenchConfig {
            blocks: 64,
            iterations: 2,
            ..Default::default()
        }
    } else {
        BenchConfig::default()
    };
    if let Some(b) = a.blocks {
        cfg.blocks = b;
    }
    if let Some(i) = a.iterations {
        cfg.iterations = i;
    }
    if let Err(e) = cfg.validate() {
        eprintln!("vram-bench: {e}");
        std::process::exit(2);
    }
    eprintln!("running compression suite...");
    let compression = run_suite(&cfg).expect("validated");
    eprintln!("running accounting overhead...");
    let accounting_overhead = accounting_overhead(if a.quick { 50 } else { 1000 });
    eprintln!("running allocation...");
    let allocation = allocation(if a.quick { 16 << 20 } else { 256 << 20 }, 5);
    let report = Report {
        environment: environment(),
        compression,
        accounting_overhead,
        allocation,
    };
    std::fs::create_dir_all(&a.out).expect("create output dir");
    std::fs::write(
        a.out.join("report.json"),
        serde_json::to_string_pretty(&report).unwrap(),
    )
    .expect("write json");
    let md = fmt_md(&report);
    std::fs::write(a.out.join("report.md"), &md).expect("write md");
    print!("{md}");
    if report
        .compression
        .results
        .iter()
        .any(|r| !r.integrity_verified)
    {
        eprintln!("INTEGRITY FAILURE");
        std::process::exit(1);
    }
}
