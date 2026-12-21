# macOS (planned, Phase 7)

**Status: not implemented.** On macOS `vramd` builds but reports every capability as `not_implemented` and serves no fabricated numbers.

## Planned approach (supported APIs only)

| Need | API |
|---|---|
| Physical memory | `sysctl hw.memsize` |
| Page counts incl. compressor | `host_statistics64(HOST_VM_INFO64)` (`compressor_page_count`, `internal/external`, `pageins/pageouts`, `swapins/swapouts`) |
| Swap usage | `sysctl vm.swapusage` |
| Pressure | `sysctl kern.memorystatus_vm_pressure_level` and `DISPATCH_SOURCE_TYPE_MEMORYPRESSURE` notifications |

macOS manages compression and swap itself and offers no supported way to configure them. V-RAM on macOS will be monitoring and advisory only, and will say so in its capability report. SIP and other protections are respected.
