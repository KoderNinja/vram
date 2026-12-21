//! macOS platform adapter.
//!
//! Strictly read-only and unprivileged. Uses only public interfaces:
//! `host_statistics64(HOST_VM_INFO64)` and `sysctlbyname` for `hw.memsize`,
//! `hw.pagesize`, `vm.swapusage` and `kern.memorystatus_vm_pressure_level`.
//!
//! macOS manages its compressor and swap files itself and offers no
//! supported configuration interface, so this adapter only monitors.
//!
//! The mapping from raw counters to V-RAM's model lives in [`model`] and is
//! platform-independent so it can be unit-tested anywhere; the FFI lives in
//! `sys` and only compiles on macOS.

pub mod model;
#[cfg(target_os = "macos")]
mod sys;

#[cfg(target_os = "macos")]
pub use adapter::MacosAdapter;

#[cfg(target_os = "macos")]
mod adapter {
    use crate::{model, sys};
    use vram_types::*;

    /// The native macOS adapter.
    #[derive(Default)]
    pub struct MacosAdapter;

    impl PlatformAdapter for MacosAdapter {
        fn platform(&self) -> &'static str {
            "macos"
        }

        fn snapshot(&self) -> Result<SystemSnapshot, PlatformError> {
            let raw = sys::read_raw()?;
            Ok(model::build_snapshot(&raw, sys::now_ms()))
        }

        fn capabilities(&self) -> CapabilityReport {
            let raw = sys::read_raw();
            model::capabilities(raw.as_ref().ok(), sys::is_root())
        }

        fn host_info(&self) -> HostInfo {
            HostInfo {
                os: "macos".into(),
                kernel: sys::sysctl_string("kern.osrelease"),
                cpu_model: sys::sysctl_string("machdep.cpu.brand_string"),
                logical_cpus: std::thread::available_parallelism()
                    .map(|n| n.get())
                    .unwrap_or(1),
                page_size: sys::page_size(),
                hostname: sys::sysctl_string("kern.hostname"),
            }
        }
    }
}
