# Architecture

```
                 ┌──────────────────────────── vramd (unprivileged) ───────────────────────────┐
 dashboard  ───► │ api (axum, /api/v1, bearer token, loopback Host guard, 64 KiB body limit)   │
 (React, served  │   │                                                                         │
  by vramd or    │ service: sampler loop ── tick() ──► Engine ──► PlatformAdapter (read-only)  │
  Vite dev)      │   │                         │  ├─ PolicyEngine + LevelGovernor (hysteresis)  │
                 │   │                         │  ├─ Predictor (EMA + trend, advisory)           │
                 │   │                         │  ├─ tiers::build (4-tier view)                  │
                 │   │                         │  └─ HealthTracker                              │
                 │   └─ TelemetryStore (SQLite: samples, events, kv)                           │
                 │ lifecycle: sd_notify READY/WATCHDOG/STOPPING, SIGTERM/SIGINT                │
                 └─────────────────────────────────────────────────────────────────────────────┘
```

## Crates

| Path | Crate | Responsibility |
|---|---|---|
| `core/types` | `vram-types` | Platform-neutral data model. `Metric<T>` provenance enum, snapshots, capability reports, policy types and validation, `PlatformAdapter` trait. |
| `core/compression` | `vram-compression` | LZ4 (`lz4_flex`, safe Rust) and Zstd codecs, `CompressedBlock` with CRC32 + length integrity and raw fallback, `AdaptiveSelector`, budgeted `CompressedStore`, seeded data generators, benchmark suite, CPU-time helpers. |
| `core/memory-policy` | `vram-policy` | Pressure classification, `LevelGovernor` hysteresis, policy evaluation per mode, thrashing detection, recommendations. Pure functions; no side effects. |
| `core/prediction` | `vram-prediction` | EMAs, least-squares trend, forecast clamping, online accuracy vs a naive baseline. |
| `core/memory-tiers` | `vram-tiers` | Builds the 4-tier report from a snapshot. |
| `core/telemetry` | `vram-telemetry` | SQLite schema (versioned via `user_version`), history with decimation, events, key/value. |
| `core/memory-engine` | `vram-engine` | `MemoryCore` trait and `Engine`: sampling, rate derivation, CPU accounting, policy, prediction, health. |
| `platforms/linux` | `vram-platform-linux` | Read-only procfs/sysfs adapter, pure parsers, zram plan generator. |
| `platforms/macos` | `vram-platform-macos` | Read-only adapter: `host_statistics64`, `sysctl` (memsize, pagesize, swapusage, pressure level). Platform-independent `model` module maps raw counters; FFI in `sys` (macOS only). |
| `daemon` | `vramd` | Config, auth, API, sampler, lifecycle, CLI. |
| `benchmarks` | `vram-bench` | Reproducible benchmark runner with environment capture. |
| `dashboard` | (npm) | React + TypeScript + Recharts UI. |

Planned directories without code yet: `platforms/windows`, `distributed/`, `core/deduplication`, `core/memory-tracker` (see ROADMAP.md).

## Key design rules

1. **Provenance everywhere.** Every reported value is a `Metric<T>`: `measured`, `derived`, `estimated`, `configured`, or `unavailable{reason}`. Missing data is stored as SQL `NULL` and plotted as a gap, never as 0.
2. **Read-only by default.** Platform adapters only read. Privileged changes are out of band (`vramd zram-plan` prints commands and rollback; it executes nothing).
3. **Platform isolation.** The engine depends only on the `PlatformAdapter` trait. Platforms without an adapter (currently Windows) use `UnsupportedAdapter`, which returns errors instead of numbers.
4. **Advisory prediction.** Forecasts can only produce `Info` recommendations with `Action::None` and never change the pressure level (tested).
5. **Validated limits.** `PolicyBudgets::validate` enforces hard safety ceilings; the engine refuses invalid policies; config updates are validated and persisted atomically.
6. **Fail safe.** If a sample fails, the last good sample is kept, the failure is recorded in health (Degraded; Failed after 5 consecutive), and the watchdog stops being pinged so systemd can restart the service.

## MemoryCore interface

```rust
pub trait MemoryCore {
    fn initialize(&mut self) -> Result<(), EngineError>;
    fn shutdown(&mut self);
    fn get_memory_stats(&self) -> Result<MemoryStats, EngineError>;
    fn get_pressure(&self) -> Result<PressureView, EngineError>;
    fn get_tier_stats(&self) -> Result<TierReport, EngineError>;
    fn get_memory_policy(&self) -> MemoryPolicy;
    fn set_memory_policy(&mut self, policy: MemoryPolicy) -> Result<(), EngineError>;
    fn get_health_status(&self) -> HealthStatus;
}
```

## Pressure classification

On macOS (no PSI) the OS pressure level (`normal/warning/critical` → `none/high/critical`) is used instead. PSI `some avg10` ≥ threshold → High; ≥ threshold/4 → Medium; ≥ 0.5 → Low. PSI `full avg10` ≥ threshold → Critical. Available-memory floor: < 3 % Critical, < 10 % High, < 20 % Medium, < 35 % Low. The result is the max of all available signals. The governor escalates after 2 consecutive higher samples (Critical immediately) and de-escalates only after `min_dwell_s` at a lower level.

## Optimization (current scope)

When optimization is active the engine emits recommendations and applies exactly one automatic action: throttling its own sampling interval when V-RAM exceeds its CPU budget. Everything else is a recommendation for the user.
