//! Generates a *reviewable* zram setup plan with rollback steps.
//!
//! V-RAM does not execute these commands. A human (or a future, explicitly
//! authorized installer) runs them. The plan refuses to proceed when zram
//! is already configured, so existing user configuration is never overwritten.

use serde::Serialize;
use vram_types::{CompressedDevice, SwapDevice};

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ZramPlan {
    pub device_size_bytes: u64,
    pub algorithm: String,
    pub swap_priority: i32,
    pub apply: Vec<String>,
    pub verify: Vec<String>,
    pub rollback: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    ExistingZram(String),
    InvalidFraction,
    UnknownTotal,
    BadAlgorithm(String),
}

impl std::fmt::Display for PlanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlanError::ExistingZram(d) => write!(
                f,
                "zram already configured ({d}); refusing to modify existing configuration"
            ),
            PlanError::InvalidFraction => write!(f, "fraction must be in (0, 1.5]"),
            PlanError::UnknownTotal => write!(f, "physical memory total is unknown"),
            PlanError::BadAlgorithm(a) => {
                write!(f, "unsupported algorithm '{a}' (use lz4, zstd, lzo-rle)")
            }
        }
    }
}
impl std::error::Error for PlanError {}

pub fn plan(
    total_physical: Option<u64>,
    fraction: f64,
    algorithm: &str,
    existing_zram: &[CompressedDevice],
    swaps: &[SwapDevice],
) -> Result<ZramPlan, PlanError> {
    let total = total_physical.ok_or(PlanError::UnknownTotal)?;
    if !(fraction.is_finite() && fraction > 0.0 && fraction <= 1.5) {
        return Err(PlanError::InvalidFraction);
    }
    if !matches!(algorithm, "lz4" | "zstd" | "lzo-rle") {
        return Err(PlanError::BadAlgorithm(algorithm.into()));
    }
    let zram: Vec<_> = existing_zram
        .iter()
        .filter(|d| d.backend == "zram")
        .collect();
    if let Some(d) = zram.first() {
        return Err(PlanError::ExistingZram(d.name.clone()));
    }
    if let Some(s) = swaps.iter().find(|s| s.is_compressed_ram) {
        return Err(PlanError::ExistingZram(s.name.clone()));
    }
    // Round down to MiB.
    let size = ((total as f64 * fraction) as u64) & !((1 << 20) - 1);
    let mut warnings = vec![
        "zram consumes physical RAM for compressed pages; it increases effective capacity only when data compresses well.".to_string(),
        "Test in a VM first. These commands require root and change live system configuration.".to_string(),
        "This plan is not persistent across reboots. For persistence use your distribution's zram-generator / zram-tools.".to_string(),
    ];
    if fraction > 1.0 {
        warnings.push("Fraction > 1.0: logical zram size exceeds physical RAM; relies on compression ratio > 1.".into());
    }
    if swaps.iter().any(|s| !s.is_compressed_ram) {
        warnings.push("Existing disk swap detected; zram will be given higher priority (100) so it is used first.".into());
    }
    Ok(ZramPlan {
        device_size_bytes: size,
        algorithm: algorithm.into(),
        swap_priority: 100,
        apply: vec![
            "sudo modprobe zram num_devices=1".into(),
            format!("echo {algorithm} | sudo tee /sys/block/zram0/comp_algorithm"),
            format!("echo {size} | sudo tee /sys/block/zram0/disksize"),
            "sudo mkswap /dev/zram0".into(),
            "sudo swapon --priority 100 /dev/zram0".into(),
        ],
        verify: vec![
            "cat /proc/swaps".into(),
            "cat /sys/block/zram0/mm_stat".into(),
            "zramctl".into(),
        ],
        rollback: vec![
            "sudo swapoff /dev/zram0   # may take time if pages must move back to RAM".into(),
            "echo 1 | sudo tee /sys/block/zram0/reset".into(),
            "sudo modprobe -r zram".into(),
        ],
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_sizes_and_rollback() {
        let p = plan(Some(16 << 30), 0.5, "zstd", &[], &[]).unwrap();
        assert_eq!(p.device_size_bytes, 8 << 30);
        assert!(p.apply.iter().any(|c| c.contains("disksize")));
        assert_eq!(p.rollback.len(), 3);
    }

    #[test]
    fn refuses_existing() {
        let sw = SwapDevice {
            name: "/dev/zram0".into(),
            kind: "partition".into(),
            size_bytes: 1,
            used_bytes: 0,
            priority: 100,
            is_compressed_ram: true,
        };
        assert!(matches!(
            plan(Some(1 << 30), 0.5, "lz4", &[], &[sw]),
            Err(PlanError::ExistingZram(_))
        ));
    }

    #[test]
    fn validates_inputs() {
        assert_eq!(
            plan(None, 0.5, "lz4", &[], &[]),
            Err(PlanError::UnknownTotal)
        );
        assert_eq!(
            plan(Some(1), 2.0, "lz4", &[], &[]),
            Err(PlanError::InvalidFraction)
        );
        assert!(matches!(
            plan(Some(1), 0.5, "rm -rf /", &[], &[]),
            Err(PlanError::BadAlgorithm(_))
        ));
    }
}
