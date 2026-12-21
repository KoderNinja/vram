//! Reproducible compression benchmark suite (used by `vram-bench` and the
//! daemon's on-demand benchmark endpoint). Criterion micro-benchmarks live
//! in `benches/`.

use crate::codec::{Codec, CompressedBlock, Lz4Codec, ZstdCodec};
use crate::cputime::thread_cpu_ns;
use crate::datagen::{generate, DataKind};
use serde::{Deserialize, Serialize};
use std::time::Instant;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchConfig {
    pub block_size: usize,
    pub blocks: usize,
    pub iterations: usize,
    pub seed: u64,
    pub zstd_levels: Vec<i32>,
    pub kinds: Vec<DataKind>,
}

impl Default for BenchConfig {
    fn default() -> Self {
        Self {
            block_size: 4096,
            blocks: 1024,
            iterations: 5,
            seed: 0x5652_414d, // "VRAM"
            zstd_levels: vec![1, 3, 9],
            kinds: DataKind::ALL.to_vec(),
        }
    }
}

impl BenchConfig {
    /// A small configuration safe to run inside the daemon on request.
    pub fn quick() -> Self {
        Self {
            blocks: 256,
            iterations: 3,
            zstd_levels: vec![1, 3],
            ..Default::default()
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        if !(64..=1 << 20).contains(&self.block_size) {
            return Err("block_size must be in [64, 1 MiB]".into());
        }
        if self.blocks == 0 || self.block_size * self.blocks > 256 << 20 {
            return Err("blocks * block_size must be in (0, 256 MiB]".into());
        }
        if !(1..=50).contains(&self.iterations) {
            return Err("iterations must be in [1, 50]".into());
        }
        if self.zstd_levels.iter().any(|l| !(1..=19).contains(l)) {
            return Err("zstd levels must be in [1, 19]".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default)]
pub struct Percentiles {
    pub p50: f64,
    pub p95: f64,
    pub p99: f64,
    pub max: f64,
}

impl Percentiles {
    pub fn from_samples(v: &mut [f64]) -> Self {
        if v.is_empty() {
            return Self::default();
        }
        v.sort_by(|a, b| a.total_cmp(b));
        let q = |p: f64| v[(((v.len() - 1) as f64) * p).round() as usize];
        Self {
            p50: q(0.50),
            p95: q(0.95),
            p99: q(0.99),
            max: v[v.len() - 1],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchResult {
    pub codec: String,
    pub data: DataKind,
    pub block_size: usize,
    pub blocks: usize,
    /// input bytes / compressed payload bytes (codec output only).
    pub codec_ratio: f64,
    /// input bytes / stored bytes after raw fallback + per-block overhead.
    pub effective_ratio: f64,
    pub raw_fallback_fraction: f64,
    /// Median over iterations, MB/s (10^6 bytes) of input processed, wall clock.
    pub compress_mb_s: f64,
    pub decompress_mb_s: f64,
    /// CPU ns per input byte (thread CPU time), median over iterations.
    pub compress_cpu_ns_per_byte: Option<f64>,
    pub decompress_cpu_ns_per_byte: Option<f64>,
    /// Per-block latency in nanoseconds across all iterations.
    pub compress_latency_ns: Percentiles,
    pub decompress_latency_ns: Percentiles,
    pub integrity_verified: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchReport {
    pub config: BenchConfig,
    pub results: Vec<BenchResult>,
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(|a, b| a.total_cmp(b));
    v[v.len() / 2]
}

pub fn run_one(codec: &dyn Codec, kind: DataKind, cfg: &BenchConfig) -> BenchResult {
    let input = generate(kind, cfg.block_size * cfg.blocks, cfg.seed);
    let blocks: Vec<&[u8]> = input.chunks(cfg.block_size).collect();
    let total = input.len() as f64;

    // One pass to compute ratios and verify integrity.
    let mut codec_bytes = 0usize;
    let mut stored = 0usize;
    let mut raw = 0usize;
    let mut integrity = true;
    let mut scratch = Vec::new();
    let mut compressed: Vec<Vec<u8>> = Vec::with_capacity(blocks.len());
    for b in &blocks {
        codec.compress_into(b, &mut scratch).expect("compress");
        codec_bytes += scratch.len();
        compressed.push(scratch.clone());
        let blk = CompressedBlock::compress(codec, b, 0.95).expect("compress");
        if blk.algorithm.is_none() {
            raw += 1;
        }
        stored += blk.stored_bytes();
        integrity &= blk.decompress(codec).map(|d| d == *b).unwrap_or(false);
    }

    let mut c_mbs = Vec::new();
    let mut d_mbs = Vec::new();
    let mut c_cpu = Vec::new();
    let mut d_cpu = Vec::new();
    let mut c_lat = Vec::with_capacity(blocks.len() * cfg.iterations);
    let mut d_lat = Vec::with_capacity(blocks.len() * cfg.iterations);
    let mut out = Vec::with_capacity(cfg.block_size * 2);
    for _ in 0..cfg.iterations {
        let cpu0 = thread_cpu_ns();
        let t0 = Instant::now();
        for b in &blocks {
            let t = Instant::now();
            codec.compress_into(b, &mut out).expect("compress");
            c_lat.push(t.elapsed().as_nanos() as f64);
        }
        let el = t0.elapsed().as_secs_f64();
        c_mbs.push(total / el / 1e6);
        if let (Some(a), Some(b)) = (cpu0, thread_cpu_ns()) {
            c_cpu.push((b - a) as f64 / total);
        }

        let cpu0 = thread_cpu_ns();
        let t0 = Instant::now();
        for (c, b) in compressed.iter().zip(&blocks) {
            let t = Instant::now();
            codec
                .decompress_into(c, b.len(), &mut out)
                .expect("decompress");
            d_lat.push(t.elapsed().as_nanos() as f64);
        }
        let el = t0.elapsed().as_secs_f64();
        d_mbs.push(total / el / 1e6);
        if let (Some(a), Some(b)) = (cpu0, thread_cpu_ns()) {
            d_cpu.push((b - a) as f64 / total);
        }
    }

    BenchResult {
        codec: codec.label(),
        data: kind,
        block_size: cfg.block_size,
        blocks: blocks.len(),
        codec_ratio: total / codec_bytes.max(1) as f64,
        effective_ratio: total / stored.max(1) as f64,
        raw_fallback_fraction: raw as f64 / blocks.len() as f64,
        compress_mb_s: median(&mut c_mbs),
        decompress_mb_s: median(&mut d_mbs),
        compress_cpu_ns_per_byte: (!c_cpu.is_empty()).then(|| median(&mut c_cpu)),
        decompress_cpu_ns_per_byte: (!d_cpu.is_empty()).then(|| median(&mut d_cpu)),
        compress_latency_ns: Percentiles::from_samples(&mut c_lat),
        decompress_latency_ns: Percentiles::from_samples(&mut d_lat),
        integrity_verified: integrity,
    }
}

pub fn run_suite(cfg: &BenchConfig) -> Result<BenchReport, String> {
    cfg.validate()?;
    let mut codecs: Vec<Box<dyn Codec>> = vec![Box::new(Lz4Codec)];
    for &l in &cfg.zstd_levels {
        codecs.push(Box::new(ZstdCodec::new(l).map_err(|e| e.to_string())?));
    }
    let mut results = Vec::new();
    for kind in &cfg.kinds {
        for c in &codecs {
            results.push(run_one(c.as_ref(), *kind, cfg));
        }
    }
    Ok(BenchReport {
        config: cfg.clone(),
        results,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles() {
        let mut v: Vec<f64> = (1..=100).map(|x| x as f64).collect();
        let p = Percentiles::from_samples(&mut v);
        assert_eq!(p.max, 100.0);
        assert!((p.p50 - 50.0).abs() <= 1.0);
        assert!((p.p99 - 99.0).abs() <= 1.0);
    }

    #[test]
    fn tiny_suite_runs_and_verifies() {
        let cfg = BenchConfig {
            blocks: 8,
            iterations: 1,
            zstd_levels: vec![1],
            ..Default::default()
        };
        let r = run_suite(&cfg).unwrap();
        assert_eq!(r.results.len(), DataKind::ALL.len() * 2);
        assert!(r.results.iter().all(|x| x.integrity_verified));
        let random = r
            .results
            .iter()
            .find(|x| x.data == DataKind::Random)
            .unwrap();
        assert_eq!(random.raw_fallback_fraction, 1.0);
        assert!(
            random.effective_ratio < 1.0,
            "random data must not look compressible"
        );
    }

    #[test]
    fn rejects_bad_config() {
        assert!(BenchConfig {
            blocks: 0,
            ..Default::default()
        }
        .validate()
        .is_err());
        assert!(BenchConfig {
            zstd_levels: vec![30],
            ..Default::default()
        }
        .validate()
        .is_err());
    }
}
