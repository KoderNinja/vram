# V-RAM

**V-RAM** is an open-source memory monitoring and optimization platform. It measures what your operating system's memory is really doing (physical RAM, compressed RAM, swap, memory pressure), classifies pressure with stable deterministic policies, forecasts short-term demand, benchmarks compression on your hardware, and tells you, with evidence, when compressed or storage-backed memory would help.

> **Status: early development (v0.1). Linux and macOS monitoring.** See [DEVELOPMENT_STATUS.md](DEVELOPMENT_STATUS.md) for exactly what works today.

![Overview](docs/screenshots/01-overview.png)

## What V-RAM does

- Reads real memory statistics from the OS (`/proc/meminfo`, `/proc/pressure/memory`, `/proc/swaps`, `/proc/vmstat`, zram `mm_stat`, zswap).
- Labels every number with its provenance: **Measured**, **Derived** (arithmetic on measurements), **Estimate** (model output), **Configured** (a limit you set) or **Unavailable**. It never shows a made-up number.
- Classifies memory pressure (PSI first, available memory as a floor) with hysteresis so the level does not flap.
- Detects thrashing (heavy swap-in while all tasks stall on memory).
- Forecasts used memory with EMAs and a linear trend, and scores every forecast against a naive "no change" baseline so you can see whether prediction helps.
- Recommends actions per policy mode (Performance, Balanced, Capacity, Custom), clamped to your budgets and hard safety limits.
- Provides a userspace LZ4/Zstd compression engine with integrity checks (CRC32 + length), raw fallback for incompressible data, adaptive algorithm selection and a budgeted compressed store.
- Benchmarks compression on page-sized data with percentile latencies and CPU cost.
- Runs as an unprivileged daemon (`vramd`) with an authenticated, loopback-only, versioned JSON API and a React dashboard.

## What V-RAM does not do

- **It does not create physical RAM.** Compressed memory still lives in RAM; swap lives on storage. Both are slower than DRAM and V-RAM never counts them as RAM.
- It does not replace or patch the kernel memory manager, and does not disable any OS protection.
- It does not read other processes' memory. Logs and the API contain aggregate numbers only.
- In this release it **does not change system configuration**. Optimization is advisory: V-RAM recommends, and can print a reviewable zram plan with rollback steps (`vramd zram-plan`), but a human applies it.
- Windows and the distributed tier are not implemented yet (they report "Not implemented" instead of fake data). macOS support is monitoring and advisory only.

## How it differs from ordinary swap

Swap is a mechanism: the kernel moves cold pages to a device. V-RAM is a control and measurement layer on top of the kernel's own mechanisms (swap, zram, zswap). It tells you whether you are under pressure, whether compression is actually paying off on your workload (effective ratio including allocator overhead), whether you are thrashing, and which configuration fits your goal, without hiding the cost of each tier.

## Supported platforms

| Platform | Monitoring | Pressure | Compressed RAM | Configuration |
|---|---|---|---|---|
| Linux ≥ 4.20 (PSI) | Yes | Yes (PSI) | zram / zswap monitoring | Plan only (manual, opt-in) |
| Linux < 4.20 | Yes | Availability-based fallback | Yes | Plan only |
| Windows | Not implemented | — | — | — |
| macOS (Apple Silicon / Intel) | Yes (host_statistics64, sysctl) | OS pressure level | Compressor monitoring | Not possible (macOS manages it) |

## Quick start (Linux or macOS)

Requirements: Rust ≥ 1.80, a C compiler (for zstd; on macOS `xcode-select --install`), Node.js ≥ 20 for the dashboard.

```bash
cargo build --release
(cd dashboard && npm ci && npm run build)

# Point the daemon at the built dashboard (config is created on first save)
mkdir -p ~/.config/vram
printf 'dashboard_dir = "%s/dashboard/dist"\n' "$PWD" > ~/.config/vram/vramd.toml

./target/release/vramd run            # starts on 127.0.0.1:7878, no root needed
./target/release/vramd token --url    # prints a dashboard URL that carries the API token
```

Other commands: `vramd snapshot` (one JSON sample), `vramd capabilities`, `vramd check-config`, `vramd zram-plan --fraction 0.5 --algorithm zstd`.

An example systemd *user* unit is in [scripts/install/vramd.service](scripts/install/vramd.service). Nothing is installed automatically.

## Configuration

`~/.config/vram/vramd.toml` (all keys optional, unknown keys rejected):

```toml
listen = "127.0.0.1:7878"      # must be loopback unless allow_non_loopback = true
sample_interval_ms = 1000      # 250..60000
retention_hours = 24           # history kept in SQLite (1..2160)
# data_dir = "/home/you/.local/share/vram"  # token + telemetry.db; default $XDG_DATA_HOME/vram
dashboard_dir = "/path/to/dashboard/dist"
optimization_on_start = false

[policy]
mode = "balanced"              # performance | balanced | capacity | custom

[policy.budgets]
max_compressed_fraction = 0.5  # of physical RAM, hard cap 1.5
max_cpu_fraction = 0.05        # of one core, hard cap 0.5
high_pressure_psi = 10.0
thrash_swapin_bytes_per_s = 8388608
min_dwell_s = 30
preferred_algorithm = "adaptive"   # lz4 | zstd | adaptive
```

## Current limitations

See [DEVELOPMENT_STATUS.md](DEVELOPMENT_STATUS.md). In short: Linux and macOS only (macOS pending verification on real hardware); advisory optimization; no automated zram/swap changes; Tauri desktop shell not yet built (the dashboard runs in a browser, served by the daemon); no side-by-side system benchmarks yet.

## Benchmarks

`cargo run --release -p vram-bench` writes `benchmarks/results/report.{json,md}` with hardware details. See [BENCHMARKS.md](BENCHMARKS.md) for results from the development machine and methodology. No system-level performance improvement is claimed yet.

## Documentation

[ARCHITECTURE.md](ARCHITECTURE.md) · [DEVELOPMENT.md](DEVELOPMENT.md) · [SECURITY.md](SECURITY.md) · [ROADMAP.md](ROADMAP.md) · [API](docs/api/README.md) · [Linux](docs/platforms/linux.md) · [Windows](docs/platforms/windows.md) · [macOS](docs/platforms/macos.md) · [CONTRIBUTING.md](CONTRIBUTING.md)

## License

Apache-2.0
