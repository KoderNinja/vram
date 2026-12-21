# Development status

_Last updated: 2026-12-21 · version 0.1.0 · milestone 1 (Linux foundation) + macOS adapter_

## Definition of done for the first milestone

| # | Criterion | Status | Evidence |
|---|---|---|---|
| 1 | Rust workspace builds | ✅ | `cargo build --workspace`, clippy `-D warnings` clean |
| 2 | Daemon starts and stops correctly | ✅ | `daemon/tests/process.rs`: real binary, SIGTERM → exit 0, "shutdown complete"; sd_notify READY/WATCHDOG/STOPPING |
| 3 | Linux memory statistics collected accurately | ✅ | API value cross-checked against `/proc/meminfo` in tests; fixture-tree tests |
| 4 | Memory pressure monitored | ✅ | PSI some/full, hysteresis-filtered level, thrashing flag |
| 5 | Compression engine works | ✅ | LZ4 + Zstd, raw fallback, adaptive selector, budgeted store |
| 6 | Compression round trips pass integrity tests | ✅ | Property tests (round trip, corruption never returns wrong data, store accounting vs model) |
| 7 | Benchmarks run and produce reproducible results | ✅ | `vram-bench` with seeded data and environment capture; Criterion benches; results in BENCHMARKS.md |
| 8 | Configuration system works | ✅ | TOML, validation, atomic 0600 writes, runtime updates persisted |
| 9 | API exposes actual telemetry | ✅ | 18 endpoints, token auth, Host guard; security tests |
| 10 | Dashboard displays real backend information | ✅ | 10 pages, verified against a live daemon under a real 9.6 GB allocation workload (screenshots in `docs/screenshots/`) |
| 11 | Unsupported features clearly labelled | ✅ | Provenance badges, capability report, "Unavailable" never shown as 0 |
| 12 | Automated tests pass | ✅ | 89 Rust tests + 3 dashboard tests, 0 failures on Linux (local run, 2026-12-21) |

## Components

### Completed
- `vram-types`: Metric provenance model, snapshots, capabilities, policy types + validation, `PlatformAdapter`.
- `vram-compression`: codecs, integrity, raw fallback, adaptive selection, budgeted store, data generators, benchmark suite, Criterion benches. Zstd contexts are reused per thread (a fresh context per 4 KiB page cost ~10 µs).
- `vram-platform-linux`: meminfo, PSI, swaps, vmstat, zram, zswap, host info, capability report, zram plan generator.
- `vram-policy`: classification, hysteresis governor, four modes, thrashing detection, CPU-budget throttling, advisory forecast notes.
- `vram-prediction`: EMA + least-squares trend, online accuracy vs naive baseline.
- `vram-tiers`: four-tier report.
- `vram-telemetry`: SQLite history/events/kv with retention and schema versioning.
- `vram-engine`: `MemoryCore`, sampling, rates, CPU accounting, health tracking.
- `vram-platform-macos`: `host_statistics64` + `sysctl` adapter (memory, compressor, swap, OS pressure level), capability report. Mapping unit-tested on all platforms; whole workspace type-checks and is clippy-clean for `aarch64-apple-darwin`. **Verified on a real Mac (2026-12-21): MacBook Air, Apple Silicon, macOS 27.2.1, rustc 1.100.1. 90 tests passed including 4 live tests. hw.memsize, swap totals, swap-in/out counters and the 16 KiB page size matched sysctl/vm_stat exactly; compressor pages were within 0.7 % (reads taken seconds apart).**
- `vramd`: config, auth, API, sampler, lifecycle, CLI (`run`, `snapshot`, `capabilities`, `check-config`, `token`, `zram-plan`).
- `vram-bench`: benchmark runner.
- Dashboard (React 19, TypeScript, Vite 8, Recharts 2): Overview, Memory Analytics, Compression, Memory Tiers, Optimization, Prediction, Performance Benchmarks, Platform Capabilities, Settings, Diagnostics.
- Docs: README, ARCHITECTURE, DEVELOPMENT, SECURITY, CONTRIBUTING, ROADMAP, BENCHMARKS, API, platform docs. CI workflow.

### In progress / next
- Opt-in privileged helper to apply and roll back zram (currently plan-only).
- System-level benchmark harness in VMs (native vs zram vs V-RAM recommendations).
- Tauri desktop shell around the existing dashboard.
- Unix-socket API transport with peer credentials.
- Per-device storage I/O stats, cgroup v2 pressure.

### Not implemented
- Windows adapter (builds report `not_implemented`).
- Distributed subsystem (Phase 8).
- Deduplication, memory classification, ML prediction.
- Installers, signed releases.

## Known issues
- CI workflow has not run yet (no remote repository). Windows/macOS CI jobs are written but unverified.
- Tauri was not built: the dashboard runs in a browser, served by `vramd` or the Vite dev server.
- The development VM had no swap or zram, so zram/swap code paths were verified with fixture trees, not a live zram device.
- Puppeteer full-page screenshots catch Recharts mid-resize; the dashboard itself renders correctly.
- Overview's "compressed memory" shows `0 B` (measured) when no zram/zswap is active, with a "No zram or zswap active" hint.

## Test results (2026-12-21, Ubuntu 24.04, kernel 6.18, rustc 1.97, Node 22)

```
cargo test --workspace --locked      89 passed, 0 failed (Linux)
npm test (vitest)                     3 passed, 0 failed
cargo clippy --all-targets -D warnings  clean
cargo audit / npm audit               no vulnerabilities
cargo clippy --target aarch64-apple-darwin  clean (type-check only)
```

## Next milestones
See [ROADMAP.md](ROADMAP.md).
