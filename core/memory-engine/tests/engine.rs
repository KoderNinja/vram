//! Engine tests with a scripted adapter (test double for the OS) plus a live
//! Linux run.
use std::sync::{Arc, Mutex};
use vram_engine::*;
use vram_types::*;

struct Scripted {
    avail: Mutex<Vec<u64>>,
    fail: Mutex<bool>,
    swap_in: Mutex<u64>,
}

impl Scripted {
    fn new(avail: Vec<u64>) -> Self {
        Self {
            avail: Mutex::new(avail),
            fail: Mutex::new(false),
            swap_in: Mutex::new(0),
        }
    }
}

const TOTAL: u64 = 8 << 30;

impl PlatformAdapter for Scripted {
    fn platform(&self) -> &'static str {
        "test"
    }
    fn capabilities(&self) -> CapabilityReport {
        CapabilityReport {
            platform: "test".into(),
            privileged: false,
            capabilities: vec![],
        }
    }
    fn host_info(&self) -> HostInfo {
        HostInfo {
            os: "test".into(),
            kernel: None,
            cpu_model: None,
            logical_cpus: 1,
            page_size: 4096,
            hostname: None,
        }
    }
    fn snapshot(&self) -> Result<SystemSnapshot, PlatformError> {
        if *self.fail.lock().unwrap() {
            return Err(PlatformError::Unsupported("injected failure".into()));
        }
        let mut v = self.avail.lock().unwrap();
        let a = if v.len() > 1 { v.remove(0) } else { v[0] };
        let mut si = self.swap_in.lock().unwrap();
        *si += 100_000;
        let m = |x| Metric::measured(x, "test");
        Ok(SystemSnapshot {
            timestamp_ms: 0,
            memory: MemoryStats {
                total_physical: m(TOTAL),
                available: m(a),
                free: m(a),
                used: Metric::derived(TOTAL - a, "t-a"),
                buffers: m(0),
                cached: m(0),
                swap_total: m(0),
                swap_free: m(0),
                swap_used: m(0),
                committed: m(0),
                commit_limit: m(0),
            },
            pressure: PressureStats {
                some: Metric::measured(
                    PsiLine {
                        avg10: 0.0,
                        ..Default::default()
                    },
                    "t",
                ),
                full: Metric::unavailable("test"),
                os_level: Metric::unavailable("test"),
            },
            swap_devices: Metric::measured(vec![], "t"),
            compressed_devices: Metric::measured(vec![], "t"),
            counters: Metric::measured(
                VmCounters {
                    pswpin: Some(*si),
                    pswpout: Some(0),
                    pgmajfault: Some(0),
                    pgfault: Some(0),
                    page_size: 4096,
                },
                "t",
            ),
        })
    }
}

#[test]
fn requires_initialize() {
    let mut e = Engine::new(
        Arc::new(Scripted::new(vec![TOTAL / 2])),
        EngineConfig::default(),
    );
    assert!(matches!(e.sample(), Err(EngineError::NotInitialized)));
    assert_eq!(e.get_health_status().state, HealthState::Starting);
    assert!(matches!(e.get_memory_stats(), Err(EngineError::NoData)));
}

#[test]
fn samples_rates_tiers_and_policy() {
    let adapter = Arc::new(Scripted::new(vec![
        TOTAL / 2,
        TOTAL / 2,
        TOTAL / 20,
        TOTAL / 20,
        TOTAL / 20,
    ]));
    let mut e = Engine::new(adapter, EngineConfig::default());
    e.initialize().unwrap();
    e.set_optimization_active(true);
    e.sample().unwrap();
    assert!(
        e.latest().unwrap().rates.is_none(),
        "rates need two samples"
    );
    std::thread::sleep(std::time::Duration::from_millis(20));
    let s = e.sample().unwrap();
    assert!(s.rates.unwrap().swap_in_bytes_per_s.unwrap() > 0.0);
    for _ in 0..3 {
        e.sample().unwrap();
    }
    let p = e.get_pressure().unwrap();
    assert_eq!(
        p.level,
        PressureLevel::High,
        "5% available is High after hysteresis"
    );
    let recs = &e.latest().unwrap().decision.recommendations;
    assert!(recs.iter().any(|r| r.id == "suggest_zram"), "{recs:?}");

    let tiers = e.get_tier_stats().unwrap();
    assert_eq!(tiers.tiers.len(), 4);
    assert_eq!(tiers.tiers[0].capacity_bytes.get(), Some(TOTAL));
    assert!(!tiers.tiers[3].capacity_bytes.is_available());
    assert_eq!(e.get_health_status().state, HealthState::Healthy);
}

#[test]
fn monitoring_only_emits_no_recommendations() {
    let mut e = Engine::new(
        Arc::new(Scripted::new(vec![TOTAL / 50])),
        EngineConfig::default(),
    );
    e.initialize().unwrap();
    for _ in 0..3 {
        e.sample().unwrap();
    }
    assert!(e.latest().unwrap().decision.recommendations.is_empty());
    assert_eq!(e.get_pressure().unwrap().level, PressureLevel::Critical);
}

#[test]
fn failures_degrade_then_fail_and_recover() {
    let a = Arc::new(Scripted::new(vec![TOTAL / 2]));
    let mut e = Engine::new(a.clone(), EngineConfig::default());
    e.initialize().unwrap();
    e.sample().unwrap();
    *a.fail.lock().unwrap() = true;
    assert!(e.sample().is_err());
    assert_eq!(e.get_health_status().state, HealthState::Degraded);
    assert!(e.get_memory_stats().is_ok(), "last good sample retained");
    for _ in 0..5 {
        let _ = e.sample();
    }
    assert_eq!(e.get_health_status().state, HealthState::Failed);
    *a.fail.lock().unwrap() = false;
    e.sample().unwrap();
    assert_eq!(e.get_health_status().state, HealthState::Healthy);
}

#[test]
fn invalid_policy_rejected() {
    let mut e = Engine::new(
        Arc::new(Scripted::new(vec![TOTAL / 2])),
        EngineConfig::default(),
    );
    let mut p = MemoryPolicy::default();
    p.budgets.max_cpu_fraction = 5.0;
    assert!(e.set_memory_policy(p).is_err());
    assert_eq!(e.get_memory_policy(), MemoryPolicy::default());
}

#[test]
fn history_is_bounded() {
    let mut e = Engine::new(
        Arc::new(Scripted::new(vec![TOTAL / 2])),
        EngineConfig {
            history_capacity: 10,
            ..Default::default()
        },
    );
    e.initialize().unwrap();
    for _ in 0..25 {
        e.sample().unwrap();
    }
    assert_eq!(e.history().count(), 10);
}
