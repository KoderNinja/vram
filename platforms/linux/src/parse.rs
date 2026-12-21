//! Pure parsers for procfs/sysfs text formats.

use std::collections::HashMap;
use vram_types::{PlatformError, PsiLine, SwapDevice, VmCounters};

fn perr(what: &str, detail: impl Into<String>) -> PlatformError {
    PlatformError::Parse {
        what: what.into(),
        detail: detail.into(),
    }
}

/// `/proc/meminfo` values, converted to bytes where the unit is `kB`.
#[derive(Debug, Clone, Default)]
pub struct MemInfo(HashMap<String, u64>);

impl MemInfo {
    pub fn get(&self, key: &str) -> Option<u64> {
        self.0.get(key).copied()
    }
}

pub fn parse_meminfo(s: &str) -> Result<MemInfo, PlatformError> {
    let mut map = HashMap::new();
    for line in s.lines() {
        let Some((k, rest)) = line.split_once(':') else {
            continue;
        };
        let mut it = rest.split_whitespace();
        let Some(num) = it.next() else { continue };
        let Ok(v) = num.parse::<u64>() else {
            return Err(perr("/proc/meminfo", format!("bad value for {k}: {num}")));
        };
        let bytes = match it.next() {
            Some("kB") => v
                .checked_mul(1024)
                .ok_or_else(|| perr("/proc/meminfo", format!("overflow in {k}")))?,
            None => v, // counts such as HugePages_Total
            Some(u) => return Err(perr("/proc/meminfo", format!("unknown unit {u} for {k}"))),
        };
        map.insert(k.trim().to_string(), bytes);
    }
    if !map.contains_key("MemTotal") {
        return Err(perr("/proc/meminfo", "MemTotal missing"));
    }
    Ok(MemInfo(map))
}

fn parse_psi_line(line: &str) -> Result<(String, PsiLine), PlatformError> {
    let mut it = line.split_whitespace();
    let kind = it
        .next()
        .ok_or_else(|| perr("psi", "empty line"))?
        .to_string();
    let mut p = PsiLine::default();
    let mut seen = 0;
    for kv in it {
        let (k, v) = kv
            .split_once('=')
            .ok_or_else(|| perr("psi", format!("bad field {kv}")))?;
        let bad = || perr("psi", format!("bad number in {kv}"));
        match k {
            "avg10" => p.avg10 = v.parse().map_err(|_| bad())?,
            "avg60" => p.avg60 = v.parse().map_err(|_| bad())?,
            "avg300" => p.avg300 = v.parse().map_err(|_| bad())?,
            "total" => p.total_us = v.parse().map_err(|_| bad())?,
            _ => continue,
        }
        seen += 1;
    }
    if seen != 4 {
        return Err(perr("psi", format!("incomplete line: {line}")));
    }
    for v in [p.avg10, p.avg60, p.avg300] {
        if !(0.0..=100.0).contains(&v) {
            return Err(perr("psi", format!("average out of range: {v}")));
        }
    }
    Ok((kind, p))
}

/// Parse `/proc/pressure/memory`. Returns (`some`, optional `full`).
pub fn parse_psi(s: &str) -> Result<(PsiLine, Option<PsiLine>), PlatformError> {
    let mut some = None;
    let mut full = None;
    for line in s.lines().filter(|l| !l.trim().is_empty()) {
        let (kind, p) = parse_psi_line(line)?;
        match kind.as_str() {
            "some" => some = Some(p),
            "full" => full = Some(p),
            _ => {}
        }
    }
    Ok((
        some.ok_or_else(|| perr("psi", "missing 'some' line"))?,
        full,
    ))
}

/// Parse `/proc/swaps` (sizes are in KiB).
pub fn parse_swaps(s: &str) -> Result<Vec<SwapDevice>, PlatformError> {
    let mut out = Vec::new();
    for line in s.lines().skip(1).filter(|l| !l.trim().is_empty()) {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 5 {
            return Err(perr("/proc/swaps", format!("short line: {line}")));
        }
        let num = |x: &str| {
            x.parse::<i64>()
                .map_err(|_| perr("/proc/swaps", format!("bad number {x}")))
        };
        let name = f[0].replace("\\040", " ");
        let is_zram = name.starts_with("/dev/zram");
        out.push(SwapDevice {
            kind: f[1].to_string(),
            size_bytes: num(f[2])?.max(0) as u64 * 1024,
            used_bytes: num(f[3])?.max(0) as u64 * 1024,
            priority: num(f[4])? as i32,
            is_compressed_ram: is_zram,
            name,
        });
    }
    Ok(out)
}

pub fn parse_vmstat(s: &str) -> VmCounters {
    let mut c = VmCounters::default();
    for line in s.lines() {
        let mut it = line.split_whitespace();
        let (Some(k), Some(v)) = (it.next(), it.next()) else {
            continue;
        };
        let v = v.parse::<u64>().ok();
        match k {
            "pswpin" => c.pswpin = v,
            "pswpout" => c.pswpout = v,
            "pgmajfault" => c.pgmajfault = v,
            "pgfault" => c.pgfault = v,
            _ => {}
        }
    }
    c
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ZramMmStat {
    pub orig_data_size: u64,
    pub compr_data_size: u64,
    pub mem_used_total: u64,
    pub mem_limit: u64,
    pub mem_used_max: u64,
    pub same_pages: u64,
}

/// Parse `/sys/block/zramN/mm_stat` (kernel >= 4.1). Only the first six
/// columns are required; newer kernels append more.
pub fn parse_zram_mm_stat(s: &str) -> Result<ZramMmStat, PlatformError> {
    let v: Result<Vec<u64>, _> = s.split_whitespace().map(|x| x.parse::<u64>()).collect();
    let v = v.map_err(|e| perr("zram mm_stat", e.to_string()))?;
    if v.len() < 6 {
        return Err(perr(
            "zram mm_stat",
            format!("expected >= 6 fields, got {}", v.len()),
        ));
    }
    Ok(ZramMmStat {
        orig_data_size: v[0],
        compr_data_size: v[1],
        mem_used_total: v[2],
        mem_limit: v[3],
        mem_used_max: v[4],
        same_pages: v[5],
    })
}

/// `lzo lzo-rle [lz4] zstd` -> `Some("lz4")`.
pub fn parse_selected_bracket(s: &str) -> Option<String> {
    let start = s.find('[')?;
    let end = s[start..].find(']')? + start;
    Some(s[start + 1..end].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEMINFO: &str = "MemTotal:       16473128 kB\nMemFree:        16037980 kB\nMemAvailable:   16107292 kB\nSwapTotal:             0 kB\nHugePages_Total:       0\nZswap:                 0 kB\n";

    #[test]
    fn meminfo_bytes() {
        let m = parse_meminfo(MEMINFO).unwrap();
        assert_eq!(m.get("MemTotal"), Some(16473128 * 1024));
        assert_eq!(m.get("HugePages_Total"), Some(0));
        assert_eq!(m.get("Nope"), None);
    }

    #[test]
    fn meminfo_rejects_garbage() {
        assert!(parse_meminfo("MemTotal: abc kB\n").is_err());
        assert!(parse_meminfo("MemFree: 1 kB\n").is_err());
        assert!(parse_meminfo("MemTotal: 1 MB\n").is_err());
        assert!(parse_meminfo("MemTotal: 99999999999999999999 kB\n").is_err());
    }

    #[test]
    fn psi_parsing() {
        let (s, f) = parse_psi("some avg10=1.50 avg60=0.20 avg300=0.00 total=12345\nfull avg10=0.10 avg60=0.00 avg300=0.00 total=99\n").unwrap();
        assert_eq!(s.avg10, 1.5);
        assert_eq!(s.total_us, 12345);
        assert_eq!(f.unwrap().total_us, 99);
        assert!(parse_psi("some avg10=x avg60=0 avg300=0 total=1").is_err());
        assert!(parse_psi("some avg10=101 avg60=0 avg300=0 total=1").is_err());
        assert!(parse_psi("full avg10=1 avg60=0 avg300=0 total=1").is_err());
    }

    #[test]
    fn swaps_parsing() {
        let s = "Filename\t\t\t\tType\t\tSize\t\tUsed\t\tPriority\n/dev/zram0                              partition\t8388604\t\t1024\t\t100\n/swap\\040file   file 2097148 0 -2\n";
        let v = parse_swaps(s).unwrap();
        assert_eq!(v.len(), 2);
        assert!(v[0].is_compressed_ram);
        assert_eq!(v[0].size_bytes, 8388604 * 1024);
        assert_eq!(v[0].used_bytes, 1024 * 1024);
        assert_eq!(v[1].name, "/swap file");
        assert_eq!(v[1].priority, -2);
        assert!(parse_swaps("Filename Type Size Used Priority\n")
            .unwrap()
            .is_empty());
    }

    #[test]
    fn zram_parsing() {
        let m = parse_zram_mm_stat("  1000  300  400  0  500  7  0  0  0\n").unwrap();
        assert_eq!(m.orig_data_size, 1000);
        assert_eq!(m.same_pages, 7);
        assert!(parse_zram_mm_stat("1 2 3").is_err());
        assert_eq!(
            parse_selected_bracket("lzo lzo-rle [zstd] lz4\n").as_deref(),
            Some("zstd")
        );
        assert_eq!(parse_selected_bracket("lzo"), None);
    }

    #[test]
    fn vmstat_parsing() {
        let c = parse_vmstat("nr_free_pages 1\npswpin 5\npswpout 6\npgfault 9\npgmajfault 7\n");
        assert_eq!(
            (c.pswpin, c.pswpout, c.pgmajfault, c.pgfault),
            (Some(5), Some(6), Some(7), Some(9))
        );
    }

    proptest::proptest! {
        #[test]
        fn parsers_never_panic(s in ".{0,400}") {
            let _ = parse_meminfo(&s);
            let _ = parse_psi(&s);
            let _ = parse_swaps(&s);
            let _ = parse_vmstat(&s);
            let _ = parse_zram_mm_stat(&s);
            let _ = parse_selected_bracket(&s);
        }
    }
}
