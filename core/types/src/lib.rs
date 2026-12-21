//! Shared data model for V-RAM.
//!
//! Every quantity that V-RAM reports is wrapped in [`Metric`], which records
//! *where the number came from*: a direct operating-system measurement, a value
//! derived arithmetically from measurements, a V-RAM estimate, a configured
//! limit, or "unavailable". The dashboard and API must never present an
//! estimate or configured limit as a measurement.

pub mod capability;
pub mod metric;
pub mod policy;
pub mod snapshot;

pub use capability::*;
pub use metric::*;
pub use policy::*;
pub use snapshot::*;

/// API contract version exposed by the daemon.
pub const API_VERSION: &str = "v1";

/// Errors produced by a platform adapter.
#[derive(Debug, thiserror::Error)]
pub enum PlatformError {
    #[error("I/O error reading {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to parse {what}: {detail}")]
    Parse { what: String, detail: String },
    #[error("capability not supported on this platform: {0}")]
    Unsupported(String),
}

/// A platform adapter provides real OS measurements. Implementations must be
/// read-only: privileged configuration is handled by separate, explicit,
/// opt-in tooling.
pub trait PlatformAdapter: Send + Sync {
    /// Short platform identifier, e.g. `"linux"`.
    fn platform(&self) -> &'static str;
    /// Report what this adapter can actually observe or do on this host.
    fn capabilities(&self) -> CapabilityReport;
    /// Take one point-in-time snapshot of system memory state.
    fn snapshot(&self) -> Result<SystemSnapshot, PlatformError>;
    /// Static host information (kernel, CPU, etc.).
    fn host_info(&self) -> HostInfo;
}
