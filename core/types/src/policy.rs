use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PolicyMode {
    Performance,
    #[default]
    Balanced,
    Capacity,
    Custom,
}

/// User-configurable limits, used directly in `Custom` mode and as hard
/// safety ceilings in every mode.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PolicyBudgets {
    /// Max compressed-RAM (zram) logical size, as a fraction of physical RAM.
    pub max_compressed_fraction: f64,
    /// Max CPU share V-RAM's own work may consume (0..=1 of one core).
    pub max_cpu_fraction: f64,
    /// PSI `some avg10` (%) at which pressure is considered "high".
    pub high_pressure_psi: f64,
    /// Swap-in rate (bytes/s) considered thrashing when combined with PSI full.
    pub thrash_swapin_bytes_per_s: f64,
    /// Minimum seconds between policy-level changes (anti-oscillation).
    pub min_dwell_s: u64,
    /// Preferred userspace compression algorithm.
    pub preferred_algorithm: CompressionPreference,
}

impl Default for PolicyBudgets {
    fn default() -> Self {
        Self {
            max_compressed_fraction: 0.5,
            max_cpu_fraction: 0.05,
            high_pressure_psi: 10.0,
            thrash_swapin_bytes_per_s: 8.0 * 1024.0 * 1024.0,
            min_dwell_s: 30,
            preferred_algorithm: CompressionPreference::Adaptive,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CompressionPreference {
    Lz4,
    Zstd,
    #[default]
    Adaptive,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryPolicy {
    pub mode: PolicyMode,
    pub budgets: PolicyBudgets,
}

impl Default for MemoryPolicy {
    fn default() -> Self {
        Self {
            mode: PolicyMode::Balanced,
            budgets: PolicyBudgets::default(),
        }
    }
}

/// Hard limits the engine enforces regardless of mode or prediction.
pub mod safety {
    pub const MAX_COMPRESSED_FRACTION: f64 = 1.5;
    pub const MAX_CPU_FRACTION: f64 = 0.5;
    pub const MIN_DWELL_S: u64 = 5;
    pub const MAX_DWELL_S: u64 = 3600;
}

#[derive(Debug, thiserror::Error, PartialEq)]
#[error("invalid policy: {0}")]
pub struct PolicyValidationError(pub String);

impl PolicyBudgets {
    pub fn validate(&self) -> Result<(), PolicyValidationError> {
        let e = |s: &str| Err(PolicyValidationError(s.into()));
        if !(self.max_compressed_fraction.is_finite()
            && self.max_compressed_fraction > 0.0
            && self.max_compressed_fraction <= safety::MAX_COMPRESSED_FRACTION)
        {
            return e("max_compressed_fraction must be in (0, 1.5]");
        }
        if !(self.max_cpu_fraction.is_finite()
            && self.max_cpu_fraction > 0.0
            && self.max_cpu_fraction <= safety::MAX_CPU_FRACTION)
        {
            return e("max_cpu_fraction must be in (0, 0.5]");
        }
        if !(self.high_pressure_psi.is_finite()
            && self.high_pressure_psi > 0.0
            && self.high_pressure_psi <= 100.0)
        {
            return e("high_pressure_psi must be in (0, 100]");
        }
        if !(self.thrash_swapin_bytes_per_s.is_finite() && self.thrash_swapin_bytes_per_s > 0.0) {
            return e("thrash_swapin_bytes_per_s must be > 0");
        }
        if self.min_dwell_s < safety::MIN_DWELL_S || self.min_dwell_s > safety::MAX_DWELL_S {
            return e("min_dwell_s must be in [5, 3600]");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_valid() {
        PolicyBudgets::default().validate().unwrap();
    }

    #[test]
    fn rejects_nan_and_out_of_range() {
        let mut b = PolicyBudgets::default();
        b.max_compressed_fraction = f64::NAN;
        assert!(b.validate().is_err());
        let mut b = PolicyBudgets::default();
        b.min_dwell_s = 1;
        assert!(b.validate().is_err());
    }

    proptest::proptest! {
        #[test]
        fn validate_never_panics(f in proptest::num::f64::ANY, c in proptest::num::f64::ANY, p in proptest::num::f64::ANY, d in 0u64..10_000) {
            let b = PolicyBudgets { max_compressed_fraction: f, max_cpu_fraction: c, high_pressure_psi: p, min_dwell_s: d, ..Default::default() };
            if b.validate().is_ok() {
                proptest::prop_assert!(f > 0.0 && f <= 1.5 && c > 0.0 && c <= 0.5 && p > 0.0 && p <= 100.0);
            }
        }
    }
}
