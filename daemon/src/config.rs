//! Daemon configuration: TOML on disk, validated on load and on every update,
//! written atomically with owner-only permissions.

use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use vram_types::MemoryPolicy;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("invalid configuration: {0}")]
    Invalid(String),
    #[error("cannot read {0}: {1}")]
    Read(PathBuf, std::io::Error),
    #[error("cannot write {0}: {1}")]
    Write(PathBuf, std::io::Error),
    #[error("cannot parse {0}: {1}")]
    Parse(PathBuf, String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LogFormat {
    #[default]
    Text,
    Json,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DaemonConfig {
    /// Address for the local API. Must be loopback unless `allow_non_loopback`.
    pub listen: SocketAddr,
    /// Opt-in escape hatch; still requires the bearer token. Not recommended.
    pub allow_non_loopback: bool,
    pub sample_interval_ms: u64,
    pub retention_hours: u64,
    pub data_dir: PathBuf,
    /// Built dashboard (`dashboard/dist`) to serve at `/`, if present.
    pub dashboard_dir: Option<PathBuf>,
    pub optimization_on_start: bool,
    pub log_format: LogFormat,
    pub policy: MemoryPolicy,
}

pub fn default_data_dir() -> PathBuf {
    if let Some(x) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(x).join("vram");
    }
    if let Some(h) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(h).join(".local/share/vram");
    }
    PathBuf::from("./vram-data")
}

pub fn default_config_path() -> PathBuf {
    if let Some(x) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(x).join("vram/vramd.toml");
    }
    if let Some(h) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(h).join(".config/vram/vramd.toml");
    }
    PathBuf::from("./vramd.toml")
}

impl Default for DaemonConfig {
    fn default() -> Self {
        Self {
            listen: "127.0.0.1:7878".parse().unwrap(),
            allow_non_loopback: false,
            sample_interval_ms: 1000,
            retention_hours: 24,
            data_dir: default_data_dir(),
            dashboard_dir: None,
            optimization_on_start: false,
            log_format: LogFormat::Text,
            policy: MemoryPolicy::default(),
        }
    }
}

pub const MIN_INTERVAL_MS: u64 = 250;
pub const MAX_INTERVAL_MS: u64 = 60_000;
pub const MAX_RETENTION_HOURS: u64 = 24 * 90;

impl DaemonConfig {
    pub fn validate(&self) -> Result<(), ConfigError> {
        let e = |s: String| Err(ConfigError::Invalid(s));
        if !self.listen.ip().is_loopback() && !self.allow_non_loopback {
            return e(format!(
                "listen address {} is not loopback; set allow_non_loopback = true to override",
                self.listen
            ));
        }
        if !(MIN_INTERVAL_MS..=MAX_INTERVAL_MS).contains(&self.sample_interval_ms) {
            return e(format!(
                "sample_interval_ms must be in [{MIN_INTERVAL_MS}, {MAX_INTERVAL_MS}]"
            ));
        }
        if !(1..=MAX_RETENTION_HOURS).contains(&self.retention_hours) {
            return e(format!(
                "retention_hours must be in [1, {MAX_RETENTION_HOURS}]"
            ));
        }
        if self.data_dir.as_os_str().is_empty() {
            return e("data_dir must not be empty".into());
        }
        self.policy
            .budgets
            .validate()
            .map_err(|x| ConfigError::Invalid(x.to_string()))?;
        Ok(())
    }

    /// Load from `path`; a missing file yields validated defaults.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let cfg = match std::fs::read_to_string(path) {
            Ok(s) => toml::from_str::<DaemonConfig>(&s)
                .map_err(|e| ConfigError::Parse(path.into(), e.to_string()))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => DaemonConfig::default(),
            Err(e) => return Err(ConfigError::Read(path.into(), e)),
        };
        cfg.validate()?;
        Ok(cfg)
    }

    /// Validate, then write atomically (temp file + rename), mode 0600.
    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        self.validate()?;
        let text = toml::to_string_pretty(self).map_err(|e| ConfigError::Invalid(e.to_string()))?;
        let w = |e| ConfigError::Write(path.into(), e);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(w)?;
        }
        let tmp = path.with_extension("toml.tmp");
        write_private(&tmp, text.as_bytes()).map_err(w)?;
        std::fs::rename(&tmp, path).map_err(w)?;
        Ok(())
    }
}

/// Write a file readable only by the owner.
pub fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    f.write_all(data)?;
    f.sync_all()
}

/// Fields that may be changed at runtime through the API.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigUpdate {
    pub sample_interval_ms: Option<u64>,
    pub retention_hours: Option<u64>,
    pub optimization_on_start: Option<bool>,
}

impl ConfigUpdate {
    pub fn apply(&self, base: &DaemonConfig) -> Result<DaemonConfig, ConfigError> {
        let mut c = base.clone();
        if let Some(v) = self.sample_interval_ms {
            c.sample_interval_ms = v;
        }
        if let Some(v) = self.retention_hours {
            c.retention_hours = v;
        }
        if let Some(v) = self.optimization_on_start {
            c.optimization_on_start = v;
        }
        c.validate()?;
        Ok(c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_valid_and_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("c/vramd.toml");
        let mut c = DaemonConfig::default();
        c.data_dir = d.path().join("data");
        c.sample_interval_ms = 500;
        c.save(&p).unwrap();
        assert_eq!(DaemonConfig::load(&p).unwrap(), c);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&p).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    #[test]
    fn missing_file_gives_defaults() {
        let d = tempfile::tempdir().unwrap();
        assert!(DaemonConfig::load(&d.path().join("none.toml")).is_ok());
    }

    #[test]
    fn rejects_malformed_and_unsafe() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("c.toml");
        for bad in [
            "listen = \"0.0.0.0:7878\"",
            "sample_interval_ms = 1",
            "retention_hours = 0",
            "unknown_key = 1",
            "sample_interval_ms = \"fast\"",
            "[policy]\nmode = \"turbo\"",
            "[policy.budgets]\nmax_cpu_fraction = 0.9",
            "this is not toml",
        ] {
            std::fs::write(&p, bad).unwrap();
            assert!(DaemonConfig::load(&p).is_err(), "accepted: {bad}");
        }
        std::fs::write(&p, "listen = \"0.0.0.0:7878\"\nallow_non_loopback = true").unwrap();
        assert!(DaemonConfig::load(&p).is_ok());
    }

    #[test]
    fn update_validation() {
        let base = DaemonConfig::default();
        assert!(ConfigUpdate {
            sample_interval_ms: Some(10),
            ..Default::default()
        }
        .apply(&base)
        .is_err());
        let c = ConfigUpdate {
            sample_interval_ms: Some(2000),
            ..Default::default()
        }
        .apply(&base)
        .unwrap();
        assert_eq!(c.sample_interval_ms, 2000);
    }
}
