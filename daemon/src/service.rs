//! Daemon service: shared state, sampling loop, telemetry persistence.

use crate::config::DaemonConfig;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::watch;
use vram_compression::bench::BenchReport;
use vram_engine::{Engine, EngineConfig, EngineSample, MemoryCore};
use vram_telemetry::{EventRow, SampleRow, TelemetryStore};
use vram_types::PlatformAdapter;

pub struct AppState {
    pub engine: Mutex<Engine>,
    pub store: Mutex<TelemetryStore>,
    pub config: RwLock<DaemonConfig>,
    /// Where runtime config changes are persisted (None = don't persist).
    pub config_path: Option<PathBuf>,
    pub token: String,
    pub last_benchmark: Mutex<Option<BenchReport>>,
    pub benchmark_running: AtomicBool,
    pub version: &'static str,
    active_recs: Mutex<BTreeSet<String>>,
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

impl AppState {
    pub fn new(
        adapter: Arc<dyn PlatformAdapter>,
        config: DaemonConfig,
        config_path: Option<PathBuf>,
        store: TelemetryStore,
        token: String,
    ) -> Result<Arc<Self>, String> {
        let mut engine = Engine::new(adapter, EngineConfig::default());
        engine
            .initialize()
            .map_err(|e| format!("engine initialization failed: {e}"))?;
        engine
            .set_memory_policy(config.policy.clone())
            .map_err(|e| e.to_string())?;
        engine.set_optimization_active(config.optimization_on_start);
        let last_benchmark = store
            .get_kv("last_benchmark")
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str(&s).ok());
        Ok(Arc::new(Self {
            engine: Mutex::new(engine),
            store: Mutex::new(store),
            config: RwLock::new(config),
            config_path,
            token,
            last_benchmark: Mutex::new(last_benchmark),
            benchmark_running: AtomicBool::new(false),
            version: env!("CARGO_PKG_VERSION"),
            active_recs: Mutex::new(BTreeSet::new()),
        }))
    }

    pub fn event(&self, severity: &str, kind: &str, message: impl Into<String>) {
        let e = EventRow {
            ts_ms: now_ms(),
            severity: severity.into(),
            kind: kind.into(),
            message: message.into(),
        };
        if let Err(err) = self.store.lock().unwrap().insert_event(&e) {
            tracing::warn!(error = %err, "failed to record event");
        }
    }

    /// One sampling step: sample engine, persist row, record events.
    pub fn tick(&self) -> Result<(), String> {
        let (sample, prev_level) = {
            let mut eng = self.engine.lock().unwrap();
            let prev = eng.latest().map(|l| l.decision.level);
            let s = eng.sample().map_err(|e| e.to_string())?.clone();
            (s, prev)
        };
        if let Some(p) = prev_level {
            if p != sample.decision.level {
                self.event(
                    "info",
                    "pressure_level",
                    format!("pressure level {:?} -> {:?}", p, sample.decision.level),
                );
            }
        }
        // Record each recommendation once while it stays active.
        {
            let mut active = self.active_recs.lock().unwrap();
            let now: BTreeSet<String> = sample
                .decision
                .recommendations
                .iter()
                .map(|r| r.id.clone())
                .collect();
            for r in &sample.decision.recommendations {
                if !active.contains(&r.id) {
                    let sev = format!("{:?}", r.severity).to_lowercase();
                    self.event(&sev, "recommendation", r.message.clone());
                }
            }
            *active = now;
        }
        let row = to_row(&sample);
        let res = self
            .store
            .lock()
            .unwrap()
            .insert_sample(&row)
            .map_err(|e| e.to_string());
        self.engine
            .lock()
            .unwrap()
            .report_subsystem("telemetry.store", res.clone());
        res
    }

    pub fn prune(&self) {
        let hours = self.config.read().unwrap().retention_hours as i64;
        let cutoff = now_ms() - hours * 3_600_000;
        match self.store.lock().unwrap().prune(cutoff) {
            Ok(n) if n > 0 => tracing::debug!(rows = n, "pruned telemetry"),
            Ok(_) => {}
            Err(e) => tracing::warn!(error = %e, "telemetry prune failed"),
        }
    }

    pub fn effective_interval(&self) -> Duration {
        let base = self.config.read().unwrap().sample_interval_ms as f64;
        let mult = self.engine.lock().unwrap().sampling_multiplier();
        Duration::from_millis((base * mult).min(crate::config::MAX_INTERVAL_MS as f64) as u64)
    }

    /// Persist the current config if a path is configured.
    pub fn persist_config(&self) -> Result<(), String> {
        if let Some(p) = &self.config_path {
            self.config
                .read()
                .unwrap()
                .save(p)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

pub fn to_row(s: &EngineSample) -> SampleRow {
    let m = &s.snapshot.memory;
    let i = |v: Option<u64>| v.map(|x| x as i64);
    let (corig, cused) = match s.snapshot.compressed_devices.observed() {
        Some(d) if !d.is_empty() => (
            Some(d.iter().map(|x| x.orig_data_bytes).sum::<u64>() as i64),
            Some(d.iter().map(|x| x.mem_used_bytes).sum::<u64>() as i64),
        ),
        Some(_) => (Some(0), Some(0)),
        None => (None, None),
    };
    SampleRow {
        ts_ms: s.snapshot.timestamp_ms as i64,
        mem_total: i(m.total_physical.get()),
        mem_available: i(m.available.get()),
        mem_used: i(m.used.get()),
        swap_total: i(m.swap_total.get()),
        swap_used: i(m.swap_used.get()),
        compressed_orig: corig,
        compressed_mem_used: cused,
        psi_some_avg10: s.snapshot.pressure.some.get().map(|p| p.avg10),
        psi_full_avg10: s.snapshot.pressure.full.get().map(|p| p.avg10),
        swap_in_bps: s.rates.and_then(|r| r.swap_in_bytes_per_s),
        swap_out_bps: s.rates.and_then(|r| r.swap_out_bytes_per_s),
        major_faults_ps: s.rates.and_then(|r| r.major_faults_per_s),
        vram_cpu_fraction: s.vram_cpu_fraction,
        pressure_level: Some(format!("{:?}", s.decision.level).to_lowercase()),
        forecast_used_fraction: s.forecast.as_ref().map(|f| f.predicted),
    }
}

/// Background sampling loop. Stops when `shutdown` flips to true.
pub async fn run_sampler(state: Arc<AppState>, mut shutdown: watch::Receiver<bool>) {
    let watchdog = crate::lifecycle::watchdog_interval();
    let mut last_prune = std::time::Instant::now();
    let mut last_ping = std::time::Instant::now();
    loop {
        let st = state.clone();
        let res = tokio::task::spawn_blocking(move || st.tick()).await;
        match res {
            Ok(Ok(())) => {
                if let Some(w) = watchdog {
                    // Only ping while sampling succeeds, so a wedged sampler trips the watchdog.
                    if last_ping.elapsed() >= w / 2 {
                        crate::lifecycle::sd_notify("WATCHDOG=1");
                        last_ping = std::time::Instant::now();
                    }
                }
            }
            Ok(Err(e)) => tracing::warn!(error = %e, "sample failed"),
            Err(e) => tracing::error!(error = %e, "sampler task panicked"),
        }
        if last_prune.elapsed() > Duration::from_secs(600) {
            let st = state.clone();
            let _ = tokio::task::spawn_blocking(move || st.prune()).await;
            last_prune = std::time::Instant::now();
        }
        let interval = state.effective_interval();
        tokio::select! {
            _ = tokio::time::sleep(interval) => {}
            _ = shutdown.changed() => break,
        }
        if *shutdown.borrow() {
            break;
        }
    }
    tracing::info!("sampler stopped");
}
