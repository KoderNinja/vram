# Roadmap

Phases are built in dependency order; later phases do not start while earlier ones are incomplete.

| Phase | Scope | Status |
|---|---|---|
| 1. Foundation | Workspace, core interfaces, config, telemetry, daemon, Linux monitoring, tests | **Done** (see DEVELOPMENT_STATUS.md) |
| 2. Compression | LZ4, Zstd, integrity, statistics, adaptive selection, benchmarks | **Done** for the userspace engine |
| 3. Linux integration | zram/zswap/swap/PSI monitoring **done**; opt-in privileged helper to apply/rollback zram with explicit consent; per-device I/O stats; cgroup v2 pressure; recovery | In progress |
| 4. Intelligence | Deterministic policies, hysteresis, anti-thrashing, EMA/trend prediction **done**; memory classification; working-set estimates; VM-based system benchmarks to validate policies | In progress |
| 5. Dashboard | React/TS/Recharts web dashboard **done**; Tauri desktop shell; live push (SSE) instead of polling | In progress |
| 6. Windows | Native adapter (GlobalMemoryStatusEx, PDH counters), capability detection, CI tests | Not started |
| 7. macOS | Native adapter (host_statistics64, vm.swapusage, memory pressure level), capability detection, verification on Apple Silicon | **Done** (monitoring/advisory) |
| 8. Distributed research | Node registry, mTLS, quotas, scheduling, remote caching experiments | Not started (by design) |
| 9. Release | Security audit, installers, signed releases, packaging | Not started |

## Next milestones

1. **Privileged helper (Linux).** A separate, minimal binary run via `pkexec`/sudo that applies a reviewed zram plan and records an exact rollback, with dry-run and VM-only testing first.
2. **System benchmark harness.** Scripted VM scenarios (memory-hungry workload under native, native + zram, V-RAM-recommended config) with p50/p95/p99 latency and completion time.
3. **Tauri shell** wrapping the existing dashboard; Unix-socket transport with peer-credential checks.
4. **Unix socket API** as the default local transport.
