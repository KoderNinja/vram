//! Selects the native platform adapter at compile time.
use std::sync::Arc;
use vram_types::*;

#[cfg(target_os = "linux")]
pub fn native_adapter() -> Arc<dyn PlatformAdapter> {
    Arc::new(vram_platform_linux::LinuxAdapter::default())
}

#[cfg(target_os = "macos")]
pub fn native_adapter() -> Arc<dyn PlatformAdapter> {
    Arc::new(vram_platform_macos::MacosAdapter)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn native_adapter() -> Arc<dyn PlatformAdapter> {
    Arc::new(UnsupportedAdapter)
}

/// Honest stand-in for platforms whose adapter is not implemented yet: it
/// reports every capability as not implemented and returns errors rather than
/// fabricated numbers.
pub struct UnsupportedAdapter;

impl PlatformAdapter for UnsupportedAdapter {
    fn platform(&self) -> &'static str {
        std::env::consts::OS
    }
    fn capabilities(&self) -> CapabilityReport {
        CapabilityReport {
            platform: std::env::consts::OS.into(),
            privileged: false,
            capabilities: vec![Capability::new(
                "memory.stats",
                "Physical memory statistics",
                CapabilityStatus::NotImplemented,
                "native adapter for this OS is planned (see ROADMAP.md)",
            )],
        }
    }
    fn snapshot(&self) -> Result<SystemSnapshot, PlatformError> {
        Err(PlatformError::Unsupported(format!(
            "no V-RAM adapter for {} yet",
            std::env::consts::OS
        )))
    }
    fn host_info(&self) -> HostInfo {
        HostInfo {
            os: std::env::consts::OS.into(),
            kernel: None,
            cpu_model: None,
            logical_cpus: 1,
            page_size: 4096,
            hostname: None,
        }
    }
}
