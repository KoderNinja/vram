# V-RAM local API (v1)

Base URL: `http://127.0.0.1:7878/api/v1` (configurable, loopback only by default).

## Authentication

Every request needs `Authorization: Bearer <token>`. The token is in `<data_dir>/api-token` (mode 0600); print it with `vramd token`. Requests must also carry a loopback `Host` header. Responses carry `Cache-Control: no-store`.

## Conventions

- JSON bodies, max 64 KiB. Unknown fields are rejected.
- Errors: `{"error": {"code": "...", "message": "..."}}` with status 400/422 (invalid input), 401 (token), 403 (non-loopback Host), 404, 409 (busy/refused), 413 (too large), 503 (no data yet).
- Byte quantities are bytes; rates are per second; fractions are 0..1; PSI values are percent.
- `Metric<T>` values are tagged objects:

```json
{"kind":"measured","value":16867459072,"source":"/proc/meminfo:MemTotal"}
{"kind":"derived","value":689963008,"formula":"MemTotal - MemAvailable"}
{"kind":"estimated","value":0.41,"method":"..."}
{"kind":"configured","value":0.5}
{"kind":"unavailable","reason":"zram module not loaded"}
```

## Endpoints

| Method | Path | Description |
|---|---|---|
| GET | `/system` | Version, platform, host info, privilege, uptime, sampling interval (configured and effective), optimization state and scope. |
| GET | `/memory` | Latest `MemoryStats`, swap devices, paging rates (`swap_in/out_bytes_per_s`, `major_faults_per_s`, `null` until two samples exist), V-RAM CPU fraction. |
| GET | `/pressure` | PSI `some`/`full`, raw and hysteresis-filtered level (`none`..`critical`), `thrashing`. |
| GET | `/tiers` | Four tiers (physical, compressed, storage, distributed) with capacity/stored/RAM cost/ratio/rates as `Metric`s and qualitative characteristics. |
| GET | `/compression` | Kernel compressed devices (zram/zswap) and userspace engine status incl. last benchmark. |
| POST | `/compression/benchmark` | Runs the quick compression suite (256 × 4 KiB blocks × 6 data types × LZ4/Zstd-1/Zstd-3). 409 if one is running. Returns the report. |
| GET | `/policy` | Current `MemoryPolicy`, optimization state, latest decision with recommendations. |
| POST | `/policy` | Body: `{"mode":"custom","budgets":{...}}`. Validated, applied, persisted to `vramd.toml`. |
| GET | `/health` | Engine state (`starting/healthy/degraded/failed/stopped`) and per-subsystem failures. |
| GET | `/platform-capabilities` | Capability report: each capability is `available`, `not_present`, `requires_privilege`, `unsupported` or `not_implemented`. |
| GET | `/configuration` | Public daemon config (no token). |
| POST | `/configuration` | Body (all optional): `{"sample_interval_ms":1000,"retention_hours":24,"optimization_on_start":false}`. `listen` cannot be changed at runtime. |
| POST | `/optimization/start` | Enable advisory policy evaluation (recommendations + self-throttling). |
| POST | `/optimization/stop` | Back to monitoring only. |
| GET | `/prediction` | Latest forecast (`kind: "estimated"`), method, accuracy vs naive baseline. |
| GET | `/history?seconds=3600&points=300` | Stored samples since now − seconds (10 s..90 d), decimated to ≤ points (10..5000). Missing values are `null`. |
| GET | `/events?limit=100` | Recent events (lifecycle, pressure changes, recommendations, config changes). |
| GET | `/zram-plan?fraction=0.5&algorithm=zstd` | Reviewable zram setup/verify/rollback commands. `executed` is always `false`. 409 if zram is already configured or input is invalid. Linux only. |

## Example

```bash
TOKEN=$(vramd token)
curl -s -H "Authorization: Bearer $TOKEN" http://127.0.0.1:7878/api/v1/pressure
curl -s -X POST -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
     -d '{"mode":"capacity","budgets":{"max_compressed_fraction":0.4}}' http://127.0.0.1:7878/api/v1/policy
```

Typed definitions: Rust in `core/types`, `core/memory-tiers`, `core/memory-engine`, `daemon/src/api.rs`; TypeScript mirror in `dashboard/src/services/types.ts`.
