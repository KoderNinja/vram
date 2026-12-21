//! Deterministic memory policy engine.
//!
//! Inputs are observed measurements (and, separately, advisory forecasts).
//! Outputs are a pressure classification and *recommendations*. Nothing in
//! this crate changes system state. The governor applies hysteresis so the
//! reported level does not oscillate on noisy input.

use serde::{Deserialize, Serialize};
use vram_types::{MemoryPolicy, PolicyMode, PressureLevel};

/// Observations for one evaluation. `None` means "not measured".
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct PolicyInput {
    pub now_s: u64,
    pub psi_some_avg10: Option<f64>,
    pub psi_full_avg10: Option<f64>,
    /// Discrete pressure level reported by the OS (macOS), if any.
    #[serde(default)]
    pub os_level: Option<PressureLevel>,
    /// MemAvailable / MemTotal.
    pub available_fraction: Option<f64>,
    pub swap_in_bytes_per_s: Option<f64>,
    pub swap_out_bytes_per_s: Option<f64>,
    /// Effective ratio of existing compressed RAM (orig / mem_used).
    pub compressed_ratio: Option<f64>,
    /// Fraction of one CPU core used by the V-RAM process.
    pub vram_cpu_fraction: Option<f64>,
    pub total_physical_bytes: Option<u64>,
    pub has_compressed_ram: bool,
    pub has_swap: bool,
    /// Advisory forecast of available fraction at the forecast horizon.
    pub forecast_available_fraction: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Warning,
    Critical,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    /// Purely informational.
    None,
    /// Suggest configuring compressed RAM; size is already clamped to budgets.
    SuggestZram { size_bytes: u64, algorithm: String },
    /// Suggest reducing swap usage (e.g. lowering vm.swappiness); user decision.
    SuggestReduceSwapping,
    /// V-RAM itself should sample less often to stay inside its CPU budget.
    ThrottleSampling { factor: f64 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recommendation {
    pub id: String,
    pub severity: Severity,
    pub message: String,
    pub action: Action,
    /// True if derived (partly) from an advisory forecast.
    pub from_forecast: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PolicyDecision {
    pub mode: PolicyMode,
    /// Instantaneous classification of this sample.
    pub raw_level: PressureLevel,
    /// Hysteresis-filtered level (what the system acts on).
    pub level: PressureLevel,
    pub thrashing: bool,
    pub recommendations: Vec<Recommendation>,
}

/// Classify a single observation. PSI is preferred; availability is a fallback
/// and a floor.
pub fn classify(input: &PolicyInput, high_psi: f64) -> PressureLevel {
    use PressureLevel as L;
    let psi_level = match (input.psi_full_avg10, input.psi_some_avg10) {
        (Some(full), _) if full >= high_psi => Some(L::Critical),
        (_, Some(some)) => Some(if some >= high_psi {
            L::High
        } else if some >= high_psi / 4.0 {
            L::Medium
        } else if some >= 0.5 {
            L::Low
        } else {
            L::None
        }),
        _ => None,
    };
    let avail_level = input.available_fraction.map(|a| {
        if a < 0.03 {
            L::Critical
        } else if a < 0.10 {
            L::High
        } else if a < 0.20 {
            L::Medium
        } else if a < 0.35 {
            L::Low
        } else {
            L::None
        }
    });
    [psi_level, avail_level, input.os_level]
        .into_iter()
        .flatten()
        .max()
        .unwrap_or(L::None)
}

/// Hysteresis: escalate after `escalate_after` consecutive higher samples;
/// de-escalate only after the lower level has persisted for `min_dwell_s`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LevelGovernor {
    pub current: PressureLevel,
    higher_streak: u32,
    lower_since: Option<u64>,
    lower_max: PressureLevel,
    pub escalate_after: u32,
    pub changes: u64,
}

impl Default for LevelGovernor {
    fn default() -> Self {
        Self {
            current: PressureLevel::None,
            higher_streak: 0,
            lower_since: None,
            lower_max: PressureLevel::None,
            escalate_after: 2,
            changes: 0,
        }
    }
}

impl LevelGovernor {
    pub fn update(&mut self, raw: PressureLevel, now_s: u64, min_dwell_s: u64) -> PressureLevel {
        use std::cmp::Ordering::*;
        match raw.cmp(&self.current) {
            Greater => {
                self.lower_since = None;
                self.higher_streak += 1;
                // Critical escalates immediately: safety over stability.
                if self.higher_streak >= self.escalate_after || raw == PressureLevel::Critical {
                    self.current = raw;
                    self.higher_streak = 0;
                    self.changes += 1;
                }
            }
            Less => {
                self.higher_streak = 0;
                match self.lower_since {
                    None => {
                        self.lower_since = Some(now_s);
                        self.lower_max = raw;
                    }
                    Some(t) => {
                        self.lower_max = self.lower_max.max(raw);
                        if now_s.saturating_sub(t) >= min_dwell_s {
                            // Drop to the highest level seen during the dwell window.
                            self.current = self.lower_max;
                            self.lower_since = None;
                            self.changes += 1;
                        }
                    }
                }
            }
            Equal => {
                self.higher_streak = 0;
                self.lower_since = None;
            }
        }
        self.current
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct PolicyEngine {
    pub governor: LevelGovernor,
}

impl PolicyEngine {
    pub fn evaluate(&mut self, policy: &MemoryPolicy, input: &PolicyInput) -> PolicyDecision {
        let b = &policy.budgets;
        let raw = classify(input, b.high_pressure_psi);
        let level = self.governor.update(raw, input.now_s, b.min_dwell_s);
        let mut recs = Vec::new();

        let thrashing = matches!(
            (input.swap_in_bytes_per_s, input.psi_full_avg10),
            (Some(si), Some(full)) if si >= b.thrash_swapin_bytes_per_s && full >= b.high_pressure_psi / 2.0
        );
        if thrashing {
            recs.push(Recommendation {
                id: "thrashing".into(),
                severity: Severity::Critical,
                message: "Thrashing detected: heavy swap-in while all tasks stall on memory. More swap will not help; reduce the working set or add physical RAM.".into(),
                action: Action::SuggestReduceSwapping,
                from_forecast: false,
            });
        }

        // When to suggest compressed RAM, by mode.
        let zram_threshold = match policy.mode {
            PolicyMode::Performance => PressureLevel::Critical,
            PolicyMode::Balanced => PressureLevel::High,
            PolicyMode::Capacity => PressureLevel::Medium,
            PolicyMode::Custom => PressureLevel::High,
        };
        if !input.has_compressed_ram && level >= zram_threshold && !thrashing {
            if let Some(total) = input.total_physical_bytes {
                // Clamp to budget and to the global safety ceiling.
                let frac = b
                    .max_compressed_fraction
                    .min(vram_types::safety::MAX_COMPRESSED_FRACTION);
                let frac = match policy.mode {
                    PolicyMode::Performance => frac.min(0.25),
                    PolicyMode::Balanced => frac.min(0.5),
                    _ => frac,
                };
                let size = ((total as f64 * frac) as u64) & !((1u64 << 20) - 1);
                let algorithm = match b.preferred_algorithm {
                    vram_types::CompressionPreference::Lz4 => "lz4",
                    _ => "zstd",
                };
                recs.push(Recommendation {
                    id: "suggest_zram".into(),
                    severity: Severity::Warning,
                    message: format!(
                        "Sustained {level:?} memory pressure and no compressed RAM configured. Consider a {} MiB zram device ({algorithm}). Review `vramd zram-plan` first.",
                        size >> 20
                    ),
                    action: Action::SuggestZram { size_bytes: size, algorithm: algorithm.into() },
                    from_forecast: false,
                });
            }
        }

        if policy.mode == PolicyMode::Performance {
            if let Some(so) = input.swap_out_bytes_per_s {
                if so > b.thrash_swapin_bytes_per_s / 4.0 {
                    recs.push(Recommendation {
                        id: "performance_swapout".into(),
                        severity: Severity::Warning,
                        message: "Performance mode: significant swap-out activity observed. Consider lowering vm.swappiness or reducing workload size.".into(),
                        action: Action::SuggestReduceSwapping,
                        from_forecast: false,
                    });
                }
            }
        }
        if policy.mode == PolicyMode::Capacity && level >= PressureLevel::Medium {
            recs.push(Recommendation {
                id: "capacity_perf_warning".into(),
                severity: Severity::Info,
                message: "Capacity mode under pressure: compressed and storage-backed memory are slower than RAM; expect higher latency.".into(),
                action: Action::None,
                from_forecast: false,
            });
        }

        if let Some(r) = input.compressed_ratio {
            if input.has_compressed_ram && r < 1.5 {
                recs.push(Recommendation {
                    id: "poor_compression".into(),
                    severity: Severity::Info,
                    message: format!("Compressed RAM is achieving only {r:.2}x including overhead; its capacity benefit is small for this workload."),
                    action: Action::None,
                    from_forecast: false,
                });
            }
        }

        if let Some(cpu) = input.vram_cpu_fraction {
            if cpu > b.max_cpu_fraction {
                recs.push(Recommendation {
                    id: "cpu_budget".into(),
                    severity: Severity::Warning,
                    message: format!("V-RAM is using {:.1}% of a core, above its {:.1}% budget; sampling will be throttled.", cpu * 100.0, b.max_cpu_fraction * 100.0),
                    action: Action::ThrottleSampling { factor: (cpu / b.max_cpu_fraction).clamp(1.0, 8.0) },
                    from_forecast: false,
                });
            }
        }

        // Forecasts are advisory: they may only produce informational output.
        if let (Some(f), Some(a)) = (input.forecast_available_fraction, input.available_fraction) {
            if f < 0.10 && a >= 0.10 {
                recs.push(Recommendation {
                    id: "forecast_low_memory".into(),
                    severity: Severity::Info,
                    message: format!(
                        "Trend forecast: available memory may fall to {:.0}% soon (estimate).",
                        f * 100.0
                    ),
                    action: Action::None,
                    from_forecast: true,
                });
            }
        }

        PolicyDecision {
            mode: policy.mode,
            raw_level: raw,
            level,
            thrashing,
            recommendations: recs,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use PressureLevel::*;

    fn inp(psi: f64, avail: f64, t: u64) -> PolicyInput {
        PolicyInput {
            now_s: t,
            psi_some_avg10: Some(psi),
            psi_full_avg10: Some(0.0),
            available_fraction: Some(avail),
            total_physical_bytes: Some(8 << 30),
            ..Default::default()
        }
    }

    #[test]
    fn classification() {
        assert_eq!(classify(&inp(0.0, 0.9, 0), 10.0), None);
        assert_eq!(classify(&inp(1.0, 0.9, 0), 10.0), Low);
        assert_eq!(classify(&inp(3.0, 0.9, 0), 10.0), Medium);
        assert_eq!(classify(&inp(12.0, 0.9, 0), 10.0), High);
        assert_eq!(classify(&inp(0.0, 0.02, 0), 10.0), Critical);
        let mut i = inp(0.0, 0.9, 0);
        i.psi_full_avg10 = Some(15.0);
        assert_eq!(classify(&i, 10.0), Critical);
        assert_eq!(classify(&PolicyInput::default(), 10.0), None);
    }

    #[test]
    fn os_level_is_respected() {
        let mut i = PolicyInput {
            os_level: Some(High),
            available_fraction: Some(0.9),
            ..Default::default()
        };
        assert_eq!(classify(&i, 10.0), High);
        i.os_level = Some(None);
        assert_eq!(classify(&i, 10.0), None);
    }

    #[test]
    fn governor_does_not_oscillate() {
        let mut g = LevelGovernor::default();
        // Alternating High/None every second for 5 minutes.
        for t in 0..300 {
            let raw = if t % 2 == 0 { High } else { None };
            g.update(raw, t, 30);
        }
        assert!(g.changes <= 1, "changes = {}", g.changes);
    }

    #[test]
    fn governor_escalates_and_recovers() {
        let mut g = LevelGovernor::default();
        assert_eq!(g.update(High, 0, 30), None);
        assert_eq!(g.update(High, 1, 30), High);
        assert_eq!(g.update(Low, 2, 30), High);
        assert_eq!(g.update(Low, 20, 30), High);
        assert_eq!(g.update(Low, 33, 30), Low);
        assert_eq!(
            g.update(Critical, 34, 30),
            Critical,
            "critical is immediate"
        );
    }

    #[test]
    fn zram_suggestion_respects_mode_and_budget() {
        let mut e = PolicyEngine::default();
        let mut p = MemoryPolicy::default();
        p.mode = PolicyMode::Capacity;
        p.budgets.max_compressed_fraction = 0.3;
        let mut d = e.evaluate(&p, &inp(5.0, 0.15, 0));
        d = if d.level < Medium {
            e.evaluate(&p, &inp(5.0, 0.15, 1))
        } else {
            d
        };
        let z = d
            .recommendations
            .iter()
            .find(|r| r.id == "suggest_zram")
            .expect("capacity suggests zram");
        match z.action {
            Action::SuggestZram { size_bytes, .. } => {
                assert!(size_bytes <= ((8u64 << 30) as f64 * 0.3) as u64)
            }
            _ => panic!(),
        }
        // Performance mode at the same pressure does not.
        let mut e = PolicyEngine::default();
        p.mode = PolicyMode::Performance;
        e.evaluate(&p, &inp(5.0, 0.15, 0));
        let d = e.evaluate(&p, &inp(5.0, 0.15, 1));
        assert!(d.recommendations.iter().all(|r| r.id != "suggest_zram"));
    }

    #[test]
    fn thrashing_detection() {
        let mut e = PolicyEngine::default();
        let p = MemoryPolicy::default();
        let mut i = inp(40.0, 0.05, 0);
        i.psi_full_avg10 = Some(20.0);
        i.swap_in_bytes_per_s = Some(64.0 * 1024.0 * 1024.0);
        i.has_swap = true;
        let d = e.evaluate(&p, &i);
        assert!(d.thrashing);
        assert!(
            d.recommendations.iter().all(|r| r.id != "suggest_zram"),
            "no capacity suggestions while thrashing"
        );
    }

    #[test]
    fn forecast_is_info_only() {
        let mut e = PolicyEngine::default();
        let mut i = inp(0.0, 0.5, 0);
        i.forecast_available_fraction = Some(0.01);
        let d = e.evaluate(&MemoryPolicy::default(), &i);
        let f: Vec<_> = d
            .recommendations
            .iter()
            .filter(|r| r.from_forecast)
            .collect();
        assert_eq!(f.len(), 1);
        assert!(f
            .iter()
            .all(|r| r.severity == Severity::Info && r.action == Action::None));
        assert_eq!(d.level, None, "forecast must not change the pressure level");
    }

    #[test]
    fn cpu_budget_throttles() {
        let mut e = PolicyEngine::default();
        let mut i = inp(0.0, 0.9, 0);
        i.vram_cpu_fraction = Some(0.2);
        let d = e.evaluate(&MemoryPolicy::default(), &i);
        assert!(d
            .recommendations
            .iter()
            .any(|r| matches!(r.action, Action::ThrottleSampling { factor } if factor > 1.0)));
    }

    proptest::proptest! {
        #[test]
        fn evaluate_total(psi in proptest::option::of(0.0f64..100.0), full in proptest::option::of(0.0f64..100.0), avail in proptest::option::of(0.0f64..1.0), si in proptest::option::of(0.0f64..1e10), t in 0u64..100000) {
            let mut e = PolicyEngine::default();
            let i = PolicyInput { now_s: t, psi_some_avg10: psi, psi_full_avg10: full, available_fraction: avail, swap_in_bytes_per_s: si, total_physical_bytes: Some(1 << 30), ..Default::default() };
            let d = e.evaluate(&MemoryPolicy::default(), &i);
            for r in &d.recommendations {
                if let Action::SuggestZram { size_bytes, .. } = r.action {
                    proptest::prop_assert!(size_bytes as f64 <= (1u64 << 30) as f64 * vram_types::safety::MAX_COMPRESSED_FRACTION);
                }
            }
        }
    }
}
