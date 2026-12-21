//! A budgeted in-process compressed store.
//!
//! Callers hand in bytes; the store keeps a compressed copy within a hard
//! byte budget. If the budget would be exceeded, the insert is rejected and
//! the caller still owns its original data (nothing is lost or truncated).

use crate::adaptive::{AdaptiveSelector, Choice, Objective};
use crate::codec::{Algorithm, Codec, CompressedBlock, CompressionError, Lz4Codec, ZstdCodec};
use crate::cputime::thread_cpu_ns;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::hash::Hash;
use std::time::Instant;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum StoreError {
    #[error("budget exceeded: need {needed} bytes, {available} available of {budget}")]
    BudgetExceeded {
        needed: usize,
        available: usize,
        budget: usize,
    },
    #[error(transparent)]
    Compression(#[from] CompressionError),
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
pub struct StoreStats {
    pub entries: u64,
    /// Sum of original lengths of stored entries.
    pub logical_bytes: u64,
    /// Bytes actually held, including per-block overhead.
    pub stored_bytes: u64,
    pub budget_bytes: u64,
    pub raw_entries: u64,
    pub lz4_entries: u64,
    pub zstd_entries: u64,
    pub inserts: u64,
    pub rejected_inserts: u64,
    pub reads: u64,
    pub integrity_failures: u64,
    pub compress_cpu_ns: u64,
    pub decompress_cpu_ns: u64,
    pub compress_wall_ns: u64,
    pub decompress_wall_ns: u64,
}

impl StoreStats {
    /// logical / stored. `None` when empty.
    pub fn ratio(&self) -> Option<f64> {
        (self.stored_bytes > 0).then(|| self.logical_bytes as f64 / self.stored_bytes as f64)
    }
    /// Net bytes saved (negative if the store costs more than it saves).
    pub fn net_saved_bytes(&self) -> i64 {
        self.logical_bytes as i64 - self.stored_bytes as i64
    }
}

pub struct CompressedStore<K> {
    map: HashMap<K, CompressedBlock>,
    selector: AdaptiveSelector,
    fixed: Option<Algorithm>,
    lz4: Lz4Codec,
    zstd: ZstdCodec,
    stats: StoreStats,
    max_ratio_to_keep: f64,
}

impl<K: Hash + Eq> CompressedStore<K> {
    /// Store using adaptive algorithm selection.
    pub fn adaptive(budget_bytes: usize, objective: Objective) -> Self {
        Self::build(budget_bytes, None, objective)
    }
    /// Store using one fixed algorithm (still falls back to raw for incompressible blocks).
    pub fn fixed(budget_bytes: usize, algorithm: Algorithm) -> Self {
        Self::build(budget_bytes, Some(algorithm), Objective::Balanced)
    }
    fn build(budget_bytes: usize, fixed: Option<Algorithm>, objective: Objective) -> Self {
        Self {
            map: HashMap::new(),
            selector: AdaptiveSelector::new(objective),
            fixed,
            lz4: Lz4Codec,
            zstd: ZstdCodec::default(),
            stats: StoreStats {
                budget_bytes: budget_bytes as u64,
                ..Default::default()
            },
            max_ratio_to_keep: 0.95,
        }
    }

    fn codec(&self, a: Algorithm) -> &dyn Codec {
        match a {
            Algorithm::Lz4 => &self.lz4,
            Algorithm::Zstd => &self.zstd,
        }
    }

    pub fn stats(&self) -> StoreStats {
        self.stats
    }
    pub fn selector(&self) -> &AdaptiveSelector {
        &self.selector
    }
    pub fn len(&self) -> usize {
        self.map.len()
    }
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Insert or replace `key`. On error, the store is unchanged.
    pub fn insert(&mut self, key: K, data: &[u8]) -> Result<(), StoreError> {
        let choice = match self.fixed {
            Some(a) => Choice::Compress(a),
            None => self.selector.choose(),
        };
        let t0 = Instant::now();
        let c0 = thread_cpu_ns();
        let block = match choice {
            Choice::StoreRaw => CompressedBlock::raw(data),
            Choice::Compress(a) => {
                CompressedBlock::compress(self.codec(a), data, self.max_ratio_to_keep)?
            }
        };
        let wall = t0.elapsed().as_nanos() as u64;
        let cpu = match (c0, thread_cpu_ns()) {
            (Some(a), Some(b)) => b.saturating_sub(a),
            _ => wall,
        };
        self.stats.compress_wall_ns += wall;
        self.stats.compress_cpu_ns += cpu;
        if let Choice::Compress(a) = choice {
            // Record what the codec achieved; a raw fallback counts as "no gain".
            let produced = if block.algorithm.is_some() {
                block.payload.len()
            } else {
                data.len() + 1
            };
            self.selector.record(a, data.len(), produced, cpu);
        }

        let old = self.map.get(&key).map(|b| b.stored_bytes()).unwrap_or(0);
        let new = block.stored_bytes();
        let base = self.stats.stored_bytes as usize - old;
        let budget = self.stats.budget_bytes as usize;
        if base + new > budget {
            self.stats.rejected_inserts += 1;
            return Err(StoreError::BudgetExceeded {
                needed: new,
                available: budget.saturating_sub(base),
                budget,
            });
        }
        self.account(&block, true);
        if let Some(prev) = self.map.insert(key, block) {
            self.account(&prev, false);
        }
        self.stats.inserts += 1;
        Ok(())
    }

    fn account(&mut self, b: &CompressedBlock, add: bool) {
        fn upd(v: &mut u64, d: u64, add: bool) {
            if add {
                *v += d
            } else {
                *v -= d
            }
        }
        let s = &mut self.stats;
        upd(&mut s.entries, 1, add);
        upd(&mut s.stored_bytes, b.stored_bytes() as u64, add);
        upd(&mut s.logical_bytes, b.original_len as u64, add);
        match b.algorithm {
            None => upd(&mut s.raw_entries, 1, add),
            Some(Algorithm::Lz4) => upd(&mut s.lz4_entries, 1, add),
            Some(Algorithm::Zstd) => upd(&mut s.zstd_entries, 1, add),
        }
    }

    pub fn get(&mut self, key: &K) -> Result<Option<Vec<u8>>, StoreError> {
        let Some(block) = self.map.get(key) else {
            return Ok(None);
        };
        let t0 = Instant::now();
        let c0 = thread_cpu_ns();
        let res = match block.algorithm {
            None => block.decompress(&self.lz4),
            Some(a) => block.decompress(self.codec(a)),
        };
        if let (Some(a), Some(b)) = (c0, thread_cpu_ns()) {
            self.stats.decompress_cpu_ns += b.saturating_sub(a);
        }
        self.stats.decompress_wall_ns += t0.elapsed().as_nanos() as u64;
        self.stats.reads += 1;
        match res {
            Ok(v) => Ok(Some(v)),
            Err(e) => {
                self.stats.integrity_failures += 1;
                Err(e.into())
            }
        }
    }

    pub fn remove(&mut self, key: &K) -> bool {
        match self.map.remove(key) {
            Some(b) => {
                self.account(&b, false);
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::datagen::{generate, DataKind};

    #[test]
    fn roundtrip_and_accounting() {
        let mut st: CompressedStore<u32> = CompressedStore::adaptive(1 << 20, Objective::Balanced);
        let pages: Vec<Vec<u8>> = (0..64)
            .map(|i| generate(DataKind::Mixed, 4096, i))
            .collect();
        for (i, p) in pages.iter().enumerate() {
            st.insert(i as u32, p).unwrap();
        }
        for (i, p) in pages.iter().enumerate() {
            assert_eq!(st.get(&(i as u32)).unwrap().as_deref(), Some(&p[..]));
        }
        let s = st.stats();
        assert_eq!(s.entries, 64);
        assert_eq!(s.logical_bytes, 64 * 4096);
        assert_eq!(s.raw_entries + s.lz4_entries + s.zstd_entries, 64);
        assert!(s.ratio().unwrap() > 1.0);
        // Replace and remove keep accounting exact.
        st.insert(0, &[1u8; 100]).unwrap();
        assert_eq!(st.stats().logical_bytes, 63 * 4096 + 100);
        assert!(st.remove(&0));
        assert!(!st.remove(&0));
        assert_eq!(st.stats().entries, 63);
    }

    #[test]
    fn budget_is_enforced_without_mutation() {
        let mut st: CompressedStore<u32> = CompressedStore::fixed(10_000, Algorithm::Lz4);
        let rnd = generate(DataKind::Random, 4096, 9);
        st.insert(1, &rnd).unwrap();
        st.insert(2, &rnd).unwrap();
        let before = st.stats();
        let err = st.insert(3, &rnd).unwrap_err();
        assert!(matches!(err, StoreError::BudgetExceeded { .. }));
        let after = st.stats();
        assert_eq!(before.stored_bytes, after.stored_bytes);
        assert_eq!(after.rejected_inserts, 1);
        assert_eq!(st.get(&3).unwrap(), None);
        assert!(after.stored_bytes <= after.budget_bytes);
    }

    #[test]
    fn incompressible_store_reports_negative_savings() {
        let mut st: CompressedStore<u32> = CompressedStore::fixed(1 << 20, Algorithm::Zstd);
        for i in 0..16 {
            st.insert(i, &generate(DataKind::Random, 4096, i as u64))
                .unwrap();
        }
        // Raw fallback + per-block overhead: the store honestly costs memory.
        assert!(st.stats().net_saved_bytes() < 0);
        assert_eq!(st.stats().raw_entries, 16);
    }
}
