use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HealthState {
    Starting,
    Healthy,
    Degraded,
    Failed,
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubsystemHealth {
    pub name: String,
    pub ok: bool,
    pub consecutive_failures: u32,
    pub total_failures: u64,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HealthStatus {
    pub state: HealthState,
    pub uptime_s: f64,
    pub subsystems: Vec<SubsystemHealth>,
}

/// Failures before a critical subsystem marks the engine Failed.
pub const FAIL_THRESHOLD: u32 = 5;
const CRITICAL: &[&str] = &["platform.snapshot"];

#[derive(Debug, Default)]
pub(crate) struct HealthTracker {
    subs: BTreeMap<String, SubsystemHealth>,
}

impl HealthTracker {
    pub fn report(&mut self, name: &str, r: Result<(), String>) {
        let e = self
            .subs
            .entry(name.to_string())
            .or_insert_with(|| SubsystemHealth {
                name: name.to_string(),
                ok: true,
                consecutive_failures: 0,
                total_failures: 0,
                last_error: None,
            });
        match r {
            Ok(()) => {
                e.ok = true;
                e.consecutive_failures = 0;
            }
            Err(msg) => {
                e.ok = false;
                e.consecutive_failures += 1;
                e.total_failures += 1;
                e.last_error = Some(msg);
            }
        }
    }

    pub fn status(&self, initialized: bool, uptime_s: f64) -> HealthStatus {
        let subsystems: Vec<_> = self.subs.values().cloned().collect();
        let state = if !initialized {
            if subsystems.is_empty() {
                HealthState::Starting
            } else {
                HealthState::Stopped
            }
        } else if subsystems.iter().any(|s| {
            CRITICAL.contains(&s.name.as_str()) && s.consecutive_failures >= FAIL_THRESHOLD
        }) {
            HealthState::Failed
        } else if subsystems.iter().any(|s| !s.ok) {
            HealthState::Degraded
        } else {
            HealthState::Healthy
        };
        HealthStatus {
            state,
            uptime_s,
            subsystems,
        }
    }
}
