//! Deterministic synthetic data generators for benchmarks and tests.
//! Seeded so benchmark inputs are reproducible across runs and machines.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DataKind {
    /// Uniform random bytes: incompressible.
    Random,
    /// All-zero pages (very common in real memory).
    Zeros,
    /// Short repeating patterns.
    Repetitive,
    /// English-like text built from a word list.
    Text,
    /// Struct-like binary records: small integers, pointers, padding.
    Binary,
    /// Page-wise mix of the above in proportions loosely resembling an
    /// anonymous-memory workload (assumption, not a measured distribution).
    Mixed,
}

impl DataKind {
    pub const ALL: [DataKind; 6] = [
        DataKind::Random,
        DataKind::Zeros,
        DataKind::Repetitive,
        DataKind::Text,
        DataKind::Binary,
        DataKind::Mixed,
    ];
}

/// SplitMix64: tiny, fast, deterministic PRNG (not cryptographic).
#[derive(Debug, Clone)]
pub struct SplitMix64(u64);

impl SplitMix64 {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n
    }
}

const WORDS: &[&str] = &[
    "memory",
    "page",
    "kernel",
    "the",
    "of",
    "and",
    "compression",
    "process",
    "a",
    "to",
    "in",
    "is",
    "swap",
    "pressure",
    "cache",
    "buffer",
    "allocation",
    "thread",
    "system",
    "for",
    "with",
    "data",
    "value",
    "user",
    "request",
    "error",
    "return",
    "function",
    "struct",
    "config",
    "network",
    "file",
    "read",
    "write",
    "time",
];

fn fill(kind: DataKind, out: &mut [u8], rng: &mut SplitMix64) {
    match kind {
        DataKind::Random => {
            for chunk in out.chunks_mut(8) {
                let v = rng.next_u64().to_le_bytes();
                chunk.copy_from_slice(&v[..chunk.len()]);
            }
        }
        DataKind::Zeros => out.fill(0),
        DataKind::Repetitive => {
            let plen = 1 + rng.below(32) as usize;
            let pat: Vec<u8> = (0..plen).map(|_| rng.next_u64() as u8).collect();
            for (i, b) in out.iter_mut().enumerate() {
                *b = pat[i % plen];
            }
        }
        DataKind::Text => {
            let mut i = 0;
            while i < out.len() {
                let w = WORDS[rng.below(WORDS.len() as u64) as usize].as_bytes();
                for &c in w.iter().chain(b" ") {
                    if i < out.len() {
                        out[i] = c;
                        i += 1;
                    }
                }
            }
        }
        DataKind::Binary => {
            // 32-byte records: id (u32), small count (u32), pointer-like u64,
            // f64 from a narrow range, 8 bytes padding.
            let base_ptr: u64 = 0x7f00_0000_0000 + (rng.below(1 << 20) << 12);
            let mut rec = [0u8; 32];
            for (n, chunk) in out.chunks_mut(32).enumerate() {
                rec[0..4].copy_from_slice(&(n as u32).to_le_bytes());
                rec[4..8].copy_from_slice(&(rng.below(16) as u32).to_le_bytes());
                rec[8..16].copy_from_slice(&(base_ptr + rng.below(4096) * 64).to_le_bytes());
                rec[16..24].copy_from_slice(&(1.0 + rng.below(1000) as f64 / 1000.0).to_le_bytes());
                rec[24..32].fill(0);
                chunk.copy_from_slice(&rec[..chunk.len()]);
            }
        }
        DataKind::Mixed => unreachable!(),
    }
}

/// Generate `len` bytes of `kind` data with a fixed seed.
pub fn generate(kind: DataKind, len: usize, seed: u64) -> Vec<u8> {
    let mut rng = SplitMix64::new(seed ^ (kind as u64).wrapping_mul(0x1234_5678_9abc));
    let mut out = vec![0u8; len];
    if kind == DataKind::Mixed {
        // Per 4 KiB page: 30% zeros, 20% binary, 20% text, 15% repetitive, 15% random.
        for page in out.chunks_mut(4096) {
            let r = rng.below(100);
            let k = match r {
                0..=29 => DataKind::Zeros,
                30..=49 => DataKind::Binary,
                50..=69 => DataKind::Text,
                70..=84 => DataKind::Repetitive,
                _ => DataKind::Random,
            };
            fill(k, page, &mut rng);
        }
    } else {
        fill(kind, &mut out, &mut rng);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deterministic() {
        for k in DataKind::ALL {
            assert_eq!(generate(k, 10_000, 5), generate(k, 10_000, 5));
        }
        assert_ne!(
            generate(DataKind::Random, 64, 1),
            generate(DataKind::Random, 64, 2)
        );
    }
}
