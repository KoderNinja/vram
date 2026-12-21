# Windows (planned, Phase 6)

**Status: not implemented.** On Windows `vramd` builds but reports every capability as `not_implemented` and serves no fabricated numbers.

## Planned approach (supported APIs only)

| Need | API |
|---|---|
| Physical/available memory, commit | `GlobalMemoryStatusEx`, `GetPerformanceInfo` |
| Paging activity | Performance counters `\Memory\Pages Input/sec`, `\Memory\Pages Output/sec`, `\Paging File(_Total)\% Usage` (PDH) |
| Compressed memory | `\Memory\Compressed Bytes` style counters where exposed; the "Memory Compression" process working set as a fallback; otherwise reported as unavailable |
| Pressure | No PSI equivalent. Derive from available memory, commit charge vs limit and paging rates, labelled as derived. `CreateMemoryResourceNotification` low/high signals. |
| Pagefile config | Read via WMI `Win32_PageFileUsage` / `Win32_PageFileSetting`. Changes would only be documented, never applied silently. |

No undocumented kernel interfaces, no replacing the Windows memory manager.
