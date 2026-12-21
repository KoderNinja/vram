//! Deterministic adaptive algorithm selection.
//!
//! Tracks exponential moving averages of compression ratio and CPU cost per
//! algorithm from *observed* operations, and picks an algorithm according to
//! an objective. Periodically probes the non-selected algorithm so its
//! statistics stay current. No machine learning.

use crate::codec::Algorithm;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Objective {
    Speed,
    Ratio,
    Balanced,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
pub struct AlgoStats {
    pub samples: u64,
    /// EMA of original/stored bytes.
    pub ratio_ema: f64,
    /// EMA of compression CPU nanoseconds per input byte.
    pub cpu_ns_per_byte_ema: f64,
}

impl AlgoStats {
    fn update(&mut self, alpha: f64, ratio: f64, ns_per_byte: f64) {
        if self.samples == 0 {
            self.ratio_ema = ratio;
            self.cpu_ns_per_byte_ema = ns_per_byte;
        } else {
            self.ratio_ema += alpha * (ratio - self.ratio_ema);
            self.cpu_ns_per_byte_ema += alpha * (ns_per_byte - self.cpu_ns_per_byte_ema);
        }
        self.samples += 1;
    }
    /// Fraction of bytes saved, `1 - 1/ratio` (negative if data grew).
    pub fn savings(&self) -> f64 {
        if self.ratio_ema <= 0.0 {
            0.0
        } else {
            1.0 - 1.0 / self.ratio_ema
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AdaptiveSelector {
    pub objective: Objective,
    pub lz4: AlgoStats,
    pub zstd: AlgoStats,
    alpha: f64,
    probe_interval: u64,
    decisions: u64,
    /// Below this ratio compression is considered not worthwhile.
    pub min_useful_ratio: f64,
    /// Balanced mode switches to zstd only if it saves this much more (absolute fraction).
    pub balanced_extra_savings: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    Compress(Algorithm),
    /// Data has been observed to be incompressible; store raw.
    StoreRaw,
}

impl AdaptiveSelector {
    pub fn new(objective: Objective) -> Self {
        Self {
            objective,
            lz4: AlgoStats::default(),
            zstd: AlgoStats::default(),
            alpha: 0.1,
            probe_interval: 64,
            decisions: 0,
            min_useful_ratio: 1.05,
            balanced_extra_savings: 0.10,
        }
    }

    pub fn stats(&self, a: Algorithm) -> &AlgoStats {
        match a {
            Algorithm::Lz4 => &self.lz4,
            Algorithm::Zstd => &self.zstd,
        }
    }

    /// Record the outcome of compressing `input_len` bytes into `stored_len`
    /// bytes using `cpu_ns` nanoseconds of CPU.
    pub fn record(&mut self, a: Algorithm, input_len: usize, stored_len: usize, cpu_ns: u64) {
        if input_len == 0 || stored_len == 0 {
            return;
        }
        let ratio = input_len as f64 / stored_len as f64;
        let nspb = cpu_ns as f64 / input_len as f64;
        let alpha = self.alpha;
        match a {
            Algorithm::Lz4 => self.lz4.update(alpha, ratio, nspb),
            Algorithm::Zstd => self.zstd.update(alpha, ratio, nspb),
        }
    }

    fn preferred(&self) -> Algorithm {
        let (l, z) = (&self.lz4, &self.zstd);
        if l.samples == 0 {
            return Algorithm::Lz4;
        }
        if z.samples == 0 {
            return Algorithm::Zstd;
        }
        match self.objective {
            Objective::Speed => {
                if z.cpu_ns_per_byte_ema < l.cpu_ns_per_byte_ema {
                    Algorithm::Zstd
                } else {
                    Algorithm::Lz4
                }
            }
            Objective::Ratio => {
                if z.ratio_ema > l.ratio_ema {
                    Algorithm::Zstd
                } else {
                    Algorithm::Lz4
                }
            }
            Objective::Balanced => {
                if z.savings() - l.savings() > self.balanced_extra_savings {
                    Algorithm::Zstd
                } else {
                    Algorithm::Lz4
                }
            }
        }
    }

    /// Choose what to do for the next block.
    pub fn choose(&mut self) -> Choice {
        self.decisions += 1;
        let pref = self.preferred();
        let probe = self.decisions % self.probe_interval == 0;
        if probe {
            // Probe the other algorithm so its statistics stay fresh.
            return Choice::Compress(match pref {
                Algorithm::Lz4 => Algorithm::Zstd,
                Algorithm::Zstd => Algorithm::Lz4,
            });
        }
        let best_ratio = self.lz4.ratio_ema.max(self.zstd.ratio_ema);
        let warmed = self.lz4.samples >= 8 && self.zstd.samples >= 1;
        if warmed && best_ratio < self.min_useful_ratio {
            return Choice::StoreRaw;
        }
        Choice::Compress(pref)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bootstraps_both_algorithms() {
        let mut s = AdaptiveSelector::new(Objective::Balanced);
        assert_eq!(s.choose(), Choice::Compress(Algorithm::Lz4));
        s.record(Algorithm::Lz4, 4096, 2048, 4096);
        assert_eq!(s.choose(), Choice::Compress(Algorithm::Zstd));
    }

    #[test]
    fn balanced_prefers_zstd_only_with_meaningful_gain() {
        let mut s = AdaptiveSelector::new(Objective::Balanced);
        for _ in 0..20 {
            s.record(Algorithm::Lz4, 4096, 2048, 4096); // 2.0x, 50% saved
            s.record(Algorithm::Zstd, 4096, 1900, 20000); // ~2.16x, 53.6% saved
        }
        assert_eq!(s.choose(), Choice::Compress(Algorithm::Lz4));
        for _ in 0..100 {
            s.record(Algorithm::Zstd, 4096, 1000, 20000); // 4x, 75% saved
        }
        assert_eq!(s.choose(), Choice::Compress(Algorithm::Zstd));
    }

    #[test]
    fn incompressible_data_stores_raw_but_still_probes() {
        let mut s = AdaptiveSelector::new(Objective::Ratio);
        for _ in 0..20 {
            s.record(Algorithm::Lz4, 4096, 4120, 1000);
            s.record(Algorithm::Zstd, 4096, 4110, 3000);
        }
        let mut raw = 0;
        let mut probes = 0;
        for _ in 0..128 {
            match s.choose() {
                Choice::StoreRaw => raw += 1,
                Choice::Compress(_) => probes += 1,
            }
        }
        assert_eq!(probes, 2);
        assert_eq!(raw, 126);
    }
}
