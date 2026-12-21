# Linux

Linux is the first and currently only supported platform.

## Data sources (all read-only)

| Data | Source | Notes |
|---|---|---|
| Physical memory, available, cached, swap totals, commit | `/proc/meminfo` | kB converted to bytes. `used` is derived as `MemTotal − MemAvailable`. |
| Memory pressure | `/proc/pressure/memory` | Linux ≥ 4.20 with `CONFIG_PSI`; some distros need `psi=1` on the kernel command line. Without PSI, classification falls back to available memory. |
| Swap devices | `/proc/swaps` | `/dev/zram*` entries are flagged as compressed RAM. |
| Paging activity | `/proc/vmstat` | `pswpin`, `pswpout`, `pgmajfault`; rates derived between samples. Counter resets yield no rate rather than a negative one. |
| zram | `/sys/block/zram*/{mm_stat,disksize,comp_algorithm}` | Devices with `disksize = 0` are skipped. Effective ratio = `orig_data_size / mem_used_total` (includes allocator overhead). |
| zswap | `/proc/meminfo` `Zswap`/`Zswapped`, `/sys/module/zswap/parameters/{enabled,compressor}` | Reported only when enabled or still holding pages. |
| Host | `/proc/sys/kernel/osrelease`, `/proc/cpuinfo`, `/proc/sys/kernel/hostname` | |

No root is required for any of these.

## Opt-in zram setup (manual)

V-RAM never changes system configuration. `vramd zram-plan` (or the dashboard's Optimization page) prints a plan sized from your `max_compressed_fraction` budget. It refuses if zram is already configured, so existing configuration is never overwritten.

Example output (16 GiB host, fraction 0.5):

```
sudo modprobe zram num_devices=1
echo zstd | sudo tee /sys/block/zram0/comp_algorithm
echo 8589934592 | sudo tee /sys/block/zram0/disksize
sudo mkswap /dev/zram0
sudo swapon --priority 100 /dev/zram0
```

Verify: `cat /proc/swaps`, `cat /sys/block/zram0/mm_stat`, `zramctl`.

Rollback:

```
sudo swapoff /dev/zram0     # may take a while if pages must move back to RAM
echo 1 | sudo tee /sys/block/zram0/reset
sudo modprobe -r zram
```

The plan is not persistent across reboots. For persistent setups use your distribution's `zram-generator` (Fedora, Arch, Debian/Ubuntu package `systemd-zram-generator`) or `zram-tools`, and test in a VM first.

## Limitations

- Per-device storage throughput and latency are not sampled yet (`/sys/block/*/stat` planned).
- cgroup v2 `memory.pressure` per service is not read yet.
- Swappiness and zswap tuning are not offered.
