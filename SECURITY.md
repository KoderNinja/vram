# Security

## Reporting

Please report vulnerabilities privately via the repository's GitHub Security Advisories ("Report a vulnerability"). Do not open public issues for security problems.

## Threat model (v0.1)

V-RAM runs a local daemon that exposes system memory statistics and accepts configuration changes. Main threats: other local users, malicious web pages in the user's browser (CSRF / DNS rebinding), malformed input, and resource exhaustion.

## Controls implemented

| Control | Implementation |
|---|---|
| Least privilege | `vramd` needs no root. Adapters are read-only. No code path writes to procfs/sysfs or runs shell commands. |
| Authentication | 256-bit random bearer token from the OS CSPRNG (`getrandom`), stored at `<data_dir>/api-token` with mode 0600 in a 0700 directory. Regenerated if malformed or group/world-readable. Constant-time comparison. Required on every `/api/*` request, including reads. |
| Network exposure | Binds `127.0.0.1:7878` by default; config validation rejects non-loopback addresses unless `allow_non_loopback = true`. |
| DNS rebinding / CSRF | Every request must carry a loopback `Host` header (`localhost`, `127.0.0.1`, `[::1]`). No CORS headers are sent, so other origins cannot read responses; the token is never stored in cookies. |
| Input validation | Typed request structs with `deny_unknown_fields`; numeric ranges validated (`PolicyBudgets::validate`, `DaemonConfig::validate`); 64 KiB body limit; query parameters clamped; zram plan only accepts `lz4`, `zstd`, `lzo-rle`. |
| No command exposure | The API cannot execute commands. `zram-plan` returns text for a human. |
| Data minimization | Only aggregate system counters are stored. No memory contents, no per-process data, no command lines. The token is never logged or returned by the API (tested). |
| Browser hardening | CSP `default-src 'self'`, `X-Frame-Options: DENY`, `nosniff`, `no-referrer`, `Cache-Control: no-store` on API responses. The dashboard keeps the token in `sessionStorage` and strips it from the URL after reading it. |
| Resource limits | Bounded in-memory history, bounded SQLite retention, single concurrent benchmark (409 otherwise) with fixed size, sampling interval ≥ 250 ms, CPU budget self-throttling. |
| Integrity | Compressed blocks carry CRC32 and length; corrupted data is never returned (property-tested). |
| Dependencies | `Cargo.lock` and `package-lock.json` committed. CI runs `cargo audit` and `npm audit` (see `.github/workflows/ci.yml`). |

## Known gaps

- Any process running as the same user can read the token file (by design: same-user processes are trusted on Unix).
- Unix domain socket transport (with peer-credential checks) is planned as an alternative to loopback TCP.
- Release signing is not set up yet (no releases exist).
- The distributed subsystem (mutual TLS, quotas, revocation) is not implemented.
- Last local audit (2026-12-21): `cargo audit` and `npm audit` clean after upgrading rusqlite to 0.44 (RUSTSEC-2026-0459 in bundled SQLite) and vitest to 5.x.
