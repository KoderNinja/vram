# Development

## Prerequisites

- Rust ≥ 1.80 (developed with 1.97), `cargo`, a C compiler (zstd-sys builds libzstd)
- Node.js ≥ 20 (developed with 22) for the dashboard
- Linux for the full test suite (the daemon/adapter tests read the live `/proc`)

## Layout

See [ARCHITECTURE.md](ARCHITECTURE.md). Rust workspace members are in `core/*`, `platforms/linux`, `daemon`, `benchmarks`. The dashboard is a separate npm project in `dashboard/`.

## Build and test

```bash
cargo build --workspace
cargo test --workspace                 # unit, property, integration, API security, end-to-end process test
cargo bench -p vram-compression        # Criterion micro-benchmarks
cargo run --release -p vram-bench      # full benchmark report
scripts/test-all.sh                    # everything CI runs on Linux
```

Dashboard:

```bash
cd dashboard
npm ci
npm run dev        # http://127.0.0.1:5173, proxies /api to vramd on 127.0.0.1:7878
npm run typecheck && npm test && npm run build
```

Run a development daemon with an isolated data dir:

```bash
cat > /tmp/vramd.toml <<TOML
data_dir = "/tmp/vram-dev"
dashboard_dir = "$PWD/dashboard/dist"
TOML
cargo run -p vramd -- --config /tmp/vramd.toml run
cargo run -p vramd -- --config /tmp/vramd.toml token --url
```

Logging: `VRAM_LOG=debug`, `log_format = "json"` for structured output.

## Test inventory

| Area | Where | Kind |
|---|---|---|
| Metric serialization, policy validation | `core/types` | unit + property |
| Codecs, integrity, raw fallback, corruption detection | `core/compression/src/codec.rs` | unit |
| Round-trip, corruption, store accounting invariants vs a model | `core/compression/tests/roundtrip_props.rs` | property (256 cases each) |
| Adaptive selection, store budget | `core/compression/src` | unit |
| Parsers (meminfo, PSI, swaps, vmstat, zram) incl. never-panic fuzzing | `platforms/linux/src/parse.rs` | unit + property |
| Adapter on fixture trees and live host | `platforms/linux/tests` | integration |
| Classification, hysteresis/oscillation, thrashing, forecast-is-advisory, CPU budget | `core/memory-policy` | unit + property |
| Forecast accuracy, clamping, bad input | `core/prediction` | unit + property |
| SQLite persistence, NULL round-trip, schema guard | `core/telemetry` | unit |
| Engine lifecycle, failure → degraded → failed → recovery, bounded history | `core/memory-engine/tests` | integration |
| Config validation/persistence/permissions, token lifecycle, Host check | `daemon/src` | unit |
| Unauthorized access, DNS rebinding, invalid/oversized input, persistence, benchmark endpoint, meminfo cross-check | `daemon/tests/api.rs` | integration / security |
| Real binary start → serve → SIGTERM → clean exit, token never logged | `daemon/tests/process.rs` | end-to-end |
| Formatting never turns missing data into 0 | `dashboard/src/services/format.test.ts` | unit |

## Conventions

- Missing data → `Metric::Unavailable { reason }` / `null`. Never 0.
- New API fields: update `dashboard/src/services/types.ts` and `docs/api/README.md`.
- Keep `core/` free of `cfg(target_os)` except CPU-time helpers.
