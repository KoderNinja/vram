//! The V-RAM memory engine.
//!
//! Platform-neutral: all OS access goes through [`PlatformAdapter`]. The
//! engine samples the adapter, derives rates, classifies pressure with
//! hysteresis, runs the (advisory) predictor, evaluates the policy and tracks
//! subsystem health. It never performs privileged system changes; the only
//! action it applies automatically is throttling its *own* sampling rate.

mod health;

pub use health::{HealthState, HealthStatus, SubsystemHealth};

use health::HealthTracker;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Instant;
use vram_compression::cputime::process_cpu_ns;
use vram_policy::{Action, PolicyDecision, PolicyEngine, PolicyInput};
use vram_prediction::{Forecast, Predictor};
use vram_tiers::TierReport;
use vram_types::*;

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("engine not initialized")]
    NotInitialized,
    #[error("no sample collected yet")]
    NoData,
    #[error(transparent)]
    Platform(#[from] PlatformError),
    #[error(transparent)]
    InvalidPolicy(#[from] PolicyValidationError),
}

/// The core engine contract (see ARCHITECTURE.md).
pub trait MemoryCore {
    fn initialize(&mut self) -> Result<(), EngineError>;
    fn shutdown(&mut self);
    fn get_memory_stats(&self) -> Result<MemoryStats, EngineError>;
    fn get_pressure(&self) -> Result<PressureView, EngineError>;
    fn get_tier_stats(&self) -> Result<TierReport, EngineError>;
    fn get_memory_policy(&self) -> MemoryPolicy;
    fn set_memory_policy(&mut self, policy: MemoryPolicy) -> Result<(), EngineError>;
    fn get_health_status(&self) -> HealthStatus;
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PressureView {
    pub stats: PressureStats,
    pub raw_level: PressureLevel,
    pub level: PressureLevel,
    pub thrashing: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EngineSample {
    pub snapshot: SystemSnapshot,
    pub rates: Option<ActivityRates>,
    pub vram_cpu_fraction: Option<f64>,
    pub decision: PolicyDecision,
    /// Advisory forecast of `used / total` at the horizon.
    pub forecast: Option<Forecast>,
}

#[derive(Debug, Clone)]
pub struct EngineConfig {
    pub history_capacity: usize,
    pub forecast_window: usize,
    pub forecast_horizon_s: f64,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            history_capacity: 3600,
            forecast_window: 60,
            forecast_horizon_s: 300.0,
        }
    }
}

pub struct Engine {
    adapter: Arc<dyn PlatformAdapter>,
    cfg: EngineConfig,
    policy: MemoryPolicy,
    policy_engine: PolicyEngine,
    predictor: Predictor,
    latest: Option<EngineSample>,
    history: VecDeque<EngineSample>,
    prev_counters: Option<(VmCounters, Instant)>,
    prev_cpu: Option<(u64, Instant)>,
    health: HealthTracker,
    capabilities: Option<CapabilityReport>,
    host: Option<HostInfo>,
    initialized: bool,
    optimization_active: bool,
    started: Instant,
}

impl Engine {
    pub fn new(adapter: Arc<dyn PlatformAdapter>, cfg: EngineConfig) -> Self {
        let predictor = Predictor::new(cfg.forecast_window, cfg.forecast_horizon_s, 0.0, 1.0);
        Self {
            adapter,
            cfg,
            policy: MemoryPolicy::default(),
            policy_engine: PolicyEngine::default(),
            predictor,
            latest: None,
            history: VecDeque::new(),
            prev_counters: None,
            prev_cpu: None,
            health: HealthTracker::default(),
            capabilities: None,
            host: None,
            initialized: false,
            optimization_active: false,
            started: Instant::now(),
        }
    }

    pub fn platform(&self) -> &'static str {
        self.adapter.platform()
    }
    pub fn capabilities(&self) -> CapabilityReport {
        self.capabilities
            .clone()
            .unwrap_or_else(|| self.adapter.capabilities())
    }
    pub fn refresh_capabilities(&mut self) {
        self.capabilities = Some(self.adapter.capabilities());
    }
    pub fn host_info(&self) -> HostInfo {
        self.host
            .clone()
            .unwrap_or_else(|| self.adapter.host_info())
    }
    pub fn latest(&self) -> Option<&EngineSample> {
        self.latest.as_ref()
    }
    pub fn history(&self) -> impl Iterator<Item = &EngineSample> {
        self.history.iter()
    }
    pub fn optimization_active(&self) -> bool {
        self.optimization_active
    }
    /// Start/stop policy *evaluation output*. Monitoring continues regardless.
    pub fn set_optimization_active(&mut self, on: bool) {
        self.optimization_active = on;
    }
    pub fn uptime_s(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }
    pub fn report_subsystem(&mut self, name: &str, result: Result<(), String>) {
        self.health.report(name, result);
    }

    /// Multiplier the daemon should apply to its sampling interval, derived
    /// from the CPU-budget rule. 1.0 when optimization is inactive.
    pub fn sampling_multiplier(&self) -> f64 {
        if !self.optimization_active {
            return 1.0;
        }
        self.latest
            .as_ref()
            .and_then(|s| {
                s.decision
                    .recommendations
                    .iter()
                    .find_map(|r| match r.action {
                        Action::ThrottleSampling { factor } => Some(factor),
                        _ => None,
                    })
            })
            .unwrap_or(1.0)
    }

    /// Take one sample. On adapter failure the previous sample is kept and the
    /// health tracker records the failure.
    pub fn sample(&mut self) -> Result<&EngineSample, EngineError> {
        if !self.initialized {
            return Err(EngineError::NotInitialized);
        }
        let snap = match self.adapter.snapshot() {
            Ok(s) => {
                self.health.report("platform.snapshot", Ok(()));
                s
            }
            Err(e) => {
                self.health.report("platform.snapshot", Err(e.to_string()));
                return Err(e.into());
            }
        };
        let now = Instant::now();

        let rates = match (&self.prev_counters, snap.counters.get()) {
            (Some((prev, t)), Some(cur)) => Some(ActivityRates::between(
                prev,
                &cur,
                now.duration_since(*t).as_secs_f64(),
            )),
            _ => None,
        };
        if let Some(c) = snap.counters.get() {
            self.prev_counters = Some((c, now));
        }

        let cpu_now = process_cpu_ns();
        let cpu_fraction = match (cpu_now, self.prev_cpu) {
            (Some(c), Some((pc, pt))) => {
                let wall = now.duration_since(pt).as_secs_f64();
                (wall > 0.0).then(|| c.saturating_sub(pc) as f64 / 1e9 / wall)
            }
            _ => None,
        };
        if let Some(c) = cpu_now {
            self.prev_cpu = Some((c, now));
        }

        let total = snap.memory.total_physical.get();
        let avail = snap.memory.available.get();
        let avail_frac = match (total, avail) {
            (Some(t), Some(a)) if t > 0 => Some(a as f64 / t as f64),
            _ => None,
        };
        let forecast = avail_frac.and_then(|a| {
            self.predictor
                .observe(self.started.elapsed().as_secs_f64(), 1.0 - a)
        });

        let (has_comp, comp_ratio) = match snap.compressed_devices.observed() {
            Some(devs) if !devs.is_empty() => {
                let orig: u64 = devs.iter().map(|d| d.orig_data_bytes).sum();
                let used: u64 = devs.iter().map(|d| d.mem_used_bytes).sum();
                (true, (used > 0).then(|| orig as f64 / used as f64))
            }
            _ => (false, None),
        };
        let has_swap = snap
            .swap_devices
            .observed()
            .map(|v| !v.is_empty())
            .unwrap_or(false);

        let input = PolicyInput {
            now_s: self.started.elapsed().as_secs(),
            psi_some_avg10: snap.pressure.some.get().map(|p| p.avg10),
            psi_full_avg10: snap.pressure.full.get().map(|p| p.avg10),
            os_level: snap.pressure.os_level.get(),
            available_fraction: avail_frac,
            swap_in_bytes_per_s: rates.and_then(|r| r.swap_in_bytes_per_s),
            swap_out_bytes_per_s: rates.and_then(|r| r.swap_out_bytes_per_s),
            compressed_ratio: comp_ratio,
            vram_cpu_fraction: cpu_fraction,
            total_physical_bytes: total,
            has_compressed_ram: has_comp,
            has_swap,
            forecast_available_fraction: forecast.as_ref().map(|f| 1.0 - f.predicted),
        };
        let mut decision = self.policy_engine.evaluate(&self.policy, &input);
        if !self.optimization_active {
            // Monitoring-only: keep classification, drop recommendations.
            decision.recommendations.clear();
        }
        if decision.level
            != self
                .latest
                .as_ref()
                .map(|l| l.decision.level)
                .unwrap_or(PressureLevel::None)
        {
            tracing::info!(level = ?decision.level, raw = ?decision.raw_level, "pressure level changed");
        }

        let sample = EngineSample {
            snapshot: snap,
            rates,
            vram_cpu_fraction: cpu_fraction,
            decision,
            forecast,
        };
        if self.history.len() == self.cfg.history_capacity {
            self.history.pop_front();
        }
        self.history.push_back(sample.clone());
        self.latest = Some(sample);
        Ok(self.latest.as_ref().unwrap())
    }
}

impl MemoryCore for Engine {
    fn initialize(&mut self) -> Result<(), EngineError> {
        self.capabilities = Some(self.adapter.capabilities());
        self.host = Some(self.adapter.host_info());
        // Validate that the adapter can produce data before declaring readiness.
        self.adapter.snapshot()?;
        self.initialized = true;
        self.started = Instant::now();
        tracing::info!(
            platform = self.adapter.platform(),
            "memory engine initialized"
        );
        Ok(())
    }
    fn shutdown(&mut self) {
        self.initialized = false;
        self.optimization_active = false;
        tracing::info!("memory engine shut down");
    }
    fn get_memory_stats(&self) -> Result<MemoryStats, EngineError> {
        Ok(self
            .latest
            .as_ref()
            .ok_or(EngineError::NoData)?
            .snapshot
            .memory
            .clone())
    }
    fn get_pressure(&self) -> Result<PressureView, EngineError> {
        let l = self.latest.as_ref().ok_or(EngineError::NoData)?;
        Ok(PressureView {
            stats: l.snapshot.pressure.clone(),
            raw_level: l.decision.raw_level,
            level: l.decision.level,
            thrashing: l.decision.thrashing,
        })
    }
    fn get_tier_stats(&self) -> Result<TierReport, EngineError> {
        let l = self.latest.as_ref().ok_or(EngineError::NoData)?;
        Ok(vram_tiers::build(&l.snapshot, l.rates.as_ref()))
    }
    fn get_memory_policy(&self) -> MemoryPolicy {
        self.policy.clone()
    }
    fn set_memory_policy(&mut self, policy: MemoryPolicy) -> Result<(), EngineError> {
        policy.budgets.validate()?;
        tracing::info!(mode = ?policy.mode, "memory policy updated");
        self.policy = policy;
        Ok(())
    }
    fn get_health_status(&self) -> HealthStatus {
        self.health.status(self.initialized, self.uptime_s())
    }
}
