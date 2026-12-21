# macOS

**Status: monitoring adapter implemented (Phase 7), pending verification on real hardware.** The code type-checks and passes clippy for `aarch64-apple-darwin`, and the counter-to-model mapping is unit-tested on every platform. The live tests (`platforms/macos/tests/live.rs`) only run on a Mac; see DEVELOPMENT_STATUS.md for whether they have been run.

## Data sources (all public, read-only, no root)

| Data | Source | Provenance |
|---|---|---|
| Physical memory | `sysctl hw.memsize` | Measured |
| Page size | `sysctl hw.pagesize` (16 KiB on Apple Silicon) | Measured |
| Free, wired, internal, external, purgeable, compressor pages; faults, swap-ins/outs | `host_statistics64(HOST_VM_INFO64)` | Measured |
| Memory used | `(internal − purgeable + wired + compressor) × page size`, the same definition as Activity Monitor's "Memory Used" | Derived |
| Available | `hw.memsize − used` (macOS has no `MemAvailable`) | Derived |
| Cached | external (file-backed) pages | Measured |
| Compressor | stored = `total_uncompressed_pages_in_compressor`, RAM cost = `compressor_page_count` | Measured |
| Swap | `sysctl vm.swapusage` (totals of the dynamic `/private/var/vm/swapfile*` files, encryption flag) | Measured |
| Pressure | `sysctl kern.memorystatus_vm_pressure_level`: 1 normal → `none`, 2 warning → `high`, 4 critical → `critical` | Measured |

Not available on macOS (reported as Unavailable, never 0): PSI stall percentages, buffers, commit charge/limit, major-fault counter (`pageins` includes ordinary file reads), compressor algorithm.

## What V-RAM does on macOS

Monitoring, pressure classification (OS level + available-memory floor), trend prediction, recommendations, userspace compression benchmarks and the dashboard. **It does not configure anything**: macOS manages its compressor and swap itself and has no supported configuration API, so the capability `compressed.configure` is reported as `unsupported`. SIP and all other protections are untouched. zram recommendations are Linux-only.

## Running

```bash
xcode-select --install          # C compiler for zstd / SQLite
cargo build --release
cargo test --workspace          # includes live checks against sysctl and vm_stat
(cd dashboard && npm ci && npm run build)
./target/release/vramd run
./target/release/vramd token --url
```

## Verification

`platforms/macos/tests/live.rs` cross-checks the adapter against the OS's own tools: `hw.memsize` vs `sysctl -n hw.memsize`, page size and compressor pages vs `vm_stat`, swap total vs `sysctl vm.swapusage`, and that a pressure level is reported.
