use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityStatus {
    /// Works now, with the daemon's current privileges.
    Available,
    /// Supported by the OS but not present / not configured on this host.
    NotPresent,
    /// Supported, but requires elevated privileges that V-RAM does not hold.
    RequiresPrivilege,
    /// Not supported by this platform or kernel.
    Unsupported,
    /// Planned in V-RAM but not implemented yet.
    NotImplemented,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Capability {
    /// Stable identifier, e.g. `"linux.psi.memory"`.
    pub id: String,
    pub name: String,
    pub status: CapabilityStatus,
    pub detail: String,
}

impl Capability {
    pub fn new(id: &str, name: &str, status: CapabilityStatus, detail: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            status,
            detail: detail.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CapabilityReport {
    pub platform: String,
    pub privileged: bool,
    pub capabilities: Vec<Capability>,
}

impl CapabilityReport {
    pub fn status_of(&self, id: &str) -> Option<CapabilityStatus> {
        self.capabilities
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.status)
    }
    pub fn is_available(&self, id: &str) -> bool {
        self.status_of(id) == Some(CapabilityStatus::Available)
    }
}
