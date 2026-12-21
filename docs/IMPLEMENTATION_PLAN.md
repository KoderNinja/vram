# Implementation plan (initial)

## Starting point (2026-12-20)

- Repository: empty; created from scratch.
- Environment: Ubuntu 24.04 VM, kernel 6.18, 4 vCPU, 16 GiB RAM, **no swap, zram module not loaded**, zswap compiled in but disabled, PSI available. Rust 1.97, Node 22, CMake present. Running as root in the sandbox (the daemon itself is designed to run unprivileged).

## Technical decisions

| Decision | Reason |
|---|---|
| `lz4_flex` (pure safe Rust) for LZ4, `zstd` crate (libzstd) for Zstd | Memory safety for LZ4; Zstd has no mature pure-Rust encoder. |
| Loopback HTTP + bearer token for IPC (axum) | Works for browser, Tauri and CLI clients on all three OSes; Host-header guard blocks DNS rebinding. Unix socket planned as an additional transport. |
| SQLite via `rusqlite` (bundled) | Reproducible builds, no system dependency. |
| Read-only adapters, plan-only zram | Prompt requires explicit opt-in for privileged changes and never assuming root. |
| Dashboard served by the daemon | Same-origin, no CORS surface; Tauri shell can wrap the same build later. |
| No Tauri build yet | Needs WebKitGTK system libraries; the web build delivers the same UI first. |

## Blockers identified

- No zram/swap in the sandbox: zram paths tested with fixture sysfs trees.
- Windows/macOS hosts unavailable: adapters deferred; CI jobs only compile portable crates.
- Tauri system dependencies not installed.

## Milestone 1 order (executed)

1. Workspace + `vram-types` (Metric provenance, adapter trait).
2. Compression engine + property tests + benchmarks (before any OS integration).
3. Linux adapter (parsers first, fixture tests, live test).
4. Policy, prediction, tiers, telemetry.
5. Engine (`MemoryCore`), health.
6. Daemon (config, auth, API, sampler, lifecycle) + security and end-to-end tests.
7. Benchmark runner.
8. Dashboard.
9. Docs, CI, audit.
