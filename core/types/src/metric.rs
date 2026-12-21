use serde::{Deserialize, Serialize};

/// A value tagged with its provenance.
///
/// Serialized as an internally tagged object, e.g.
/// `{"kind":"measured","value":123}` or
/// `{"kind":"unavailable","reason":"..."}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Metric<T> {
    /// Read directly from an operating-system interface.
    Measured { value: T, source: String },
    /// Computed arithmetically from measured values (no modelling).
    Derived { value: T, formula: String },
    /// A V-RAM model output (prediction, heuristic). Never authoritative.
    Estimated { value: T, method: String },
    /// A limit or setting chosen by configuration, not observed.
    Configured { value: T },
    /// Not available on this host / platform / privilege level.
    Unavailable { reason: String },
}

impl<T> Metric<T> {
    pub fn measured(value: T, source: impl Into<String>) -> Self {
        Metric::Measured {
            value,
            source: source.into(),
        }
    }
    pub fn derived(value: T, formula: impl Into<String>) -> Self {
        Metric::Derived {
            value,
            formula: formula.into(),
        }
    }
    pub fn estimated(value: T, method: impl Into<String>) -> Self {
        Metric::Estimated {
            value,
            method: method.into(),
        }
    }
    pub fn unavailable(reason: impl Into<String>) -> Self {
        Metric::Unavailable {
            reason: reason.into(),
        }
    }
    /// The underlying value, regardless of provenance.
    pub fn value(&self) -> Option<&T> {
        match self {
            Metric::Measured { value, .. }
            | Metric::Derived { value, .. }
            | Metric::Estimated { value, .. }
            | Metric::Configured { value } => Some(value),
            Metric::Unavailable { .. } => None,
        }
    }
    /// The value only if it came from the OS (measured or derived from measurements).
    pub fn observed(&self) -> Option<&T> {
        match self {
            Metric::Measured { value, .. } | Metric::Derived { value, .. } => Some(value),
            _ => None,
        }
    }
    pub fn is_available(&self) -> bool {
        !matches!(self, Metric::Unavailable { .. })
    }
}

impl<T: Copy> Metric<T> {
    pub fn get(&self) -> Option<T> {
        self.value().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_with_kind_tag() {
        let m = Metric::measured(42u64, "/proc/meminfo:MemTotal");
        let s = serde_json::to_string(&m).unwrap();
        assert_eq!(
            s,
            r#"{"kind":"measured","value":42,"source":"/proc/meminfo:MemTotal"}"#
        );
        let u: Metric<u64> = Metric::unavailable("no zram");
        let s = serde_json::to_string(&u).unwrap();
        assert_eq!(s, r#"{"kind":"unavailable","reason":"no zram"}"#);
    }

    #[test]
    fn observed_excludes_estimates() {
        assert_eq!(Metric::estimated(1u64, "ema").observed(), None);
        assert_eq!(Metric::Configured { value: 1u64 }.observed(), None);
        assert_eq!(Metric::derived(1u64, "a-b").observed(), Some(&1));
    }

    proptest::proptest! {
        #[test]
        fn metric_roundtrip(v in proptest::num::u64::ANY, which in 0u8..5) {
            let m = match which {
                0 => Metric::measured(v, "x"),
                1 => Metric::derived(v, "y"),
                2 => Metric::estimated(v, "z"),
                3 => Metric::Configured { value: v },
                _ => Metric::unavailable("n/a"),
            };
            let s = serde_json::to_string(&m).unwrap();
            let back: Metric<u64> = serde_json::from_str(&s).unwrap();
            proptest::prop_assert_eq!(m, back);
        }
    }
}
