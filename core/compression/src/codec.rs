use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Algorithm {
    Lz4,
    Zstd,
}

impl fmt::Display for Algorithm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Algorithm::Lz4 => write!(f, "lz4"),
            Algorithm::Zstd => write!(f, "zstd"),
        }
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CompressionError {
    #[error("{algorithm} compression failed: {detail}")]
    Compress {
        algorithm: Algorithm,
        detail: String,
    },
    #[error("{algorithm} decompression failed: {detail}")]
    Decompress {
        algorithm: Algorithm,
        detail: String,
    },
    #[error("integrity check failed: {0}")]
    Integrity(String),
    #[error("input too large: {0} bytes (max {1})")]
    TooLarge(usize, usize),
    #[error("invalid zstd level {0} (allowed 1..=19)")]
    InvalidLevel(i32),
}

/// Largest single block accepted (64 MiB). Bounds memory use per operation.
pub const MAX_BLOCK_BYTES: usize = 64 * 1024 * 1024;

pub trait Codec: Send + Sync {
    fn algorithm(&self) -> Algorithm;
    /// Compress `input`, replacing the contents of `out`.
    fn compress_into(&self, input: &[u8], out: &mut Vec<u8>) -> Result<(), CompressionError>;
    /// Decompress `input` whose original length is `original_len`.
    fn decompress_into(
        &self,
        input: &[u8],
        original_len: usize,
        out: &mut Vec<u8>,
    ) -> Result<(), CompressionError>;
    fn label(&self) -> String {
        self.algorithm().to_string()
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Lz4Codec;

impl Codec for Lz4Codec {
    fn algorithm(&self) -> Algorithm {
        Algorithm::Lz4
    }
    fn compress_into(&self, input: &[u8], out: &mut Vec<u8>) -> Result<(), CompressionError> {
        out.clear();
        out.resize(lz4_flex::block::get_maximum_output_size(input.len()), 0);
        let n =
            lz4_flex::block::compress_into(input, out).map_err(|e| CompressionError::Compress {
                algorithm: Algorithm::Lz4,
                detail: e.to_string(),
            })?;
        out.truncate(n);
        Ok(())
    }
    fn decompress_into(
        &self,
        input: &[u8],
        original_len: usize,
        out: &mut Vec<u8>,
    ) -> Result<(), CompressionError> {
        out.clear();
        out.resize(original_len, 0);
        let n = lz4_flex::block::decompress_into(input, out).map_err(|e| {
            CompressionError::Decompress {
                algorithm: Algorithm::Lz4,
                detail: e.to_string(),
            }
        })?;
        if n != original_len {
            return Err(CompressionError::Integrity(format!(
                "lz4 produced {n} bytes, expected {original_len}"
            )));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ZstdCodec {
    level: i32,
}

impl ZstdCodec {
    pub fn new(level: i32) -> Result<Self, CompressionError> {
        if !(1..=19).contains(&level) {
            return Err(CompressionError::InvalidLevel(level));
        }
        Ok(Self { level })
    }
    pub fn level(&self) -> i32 {
        self.level
    }
}

impl Default for ZstdCodec {
    fn default() -> Self {
        Self { level: 3 }
    }
}

impl Codec for ZstdCodec {
    fn algorithm(&self) -> Algorithm {
        Algorithm::Zstd
    }
    fn label(&self) -> String {
        format!("zstd-{}", self.level)
    }
    fn compress_into(&self, input: &[u8], out: &mut Vec<u8>) -> Result<(), CompressionError> {
        out.clear();
        out.resize(zstd::zstd_safe::compress_bound(input.len()), 0);
        let level = self.level;
        let n = ZSTD_CTX
            .with(|c| {
                let mut c = c.borrow_mut();
                let ctx = c.compressor(level)?;
                ctx.compress_to_buffer(input, out.as_mut_slice())
            })
            .map_err(|e| CompressionError::Compress {
                algorithm: Algorithm::Zstd,
                detail: e.to_string(),
            })?;
        out.truncate(n);
        Ok(())
    }
    fn decompress_into(
        &self,
        input: &[u8],
        original_len: usize,
        out: &mut Vec<u8>,
    ) -> Result<(), CompressionError> {
        out.clear();
        out.resize(original_len, 0);
        let n = ZSTD_CTX
            .with(|c| {
                let mut c = c.borrow_mut();
                let ctx = c.decompressor()?;
                ctx.decompress_to_buffer(input, out.as_mut_slice())
            })
            .map_err(|e| CompressionError::Decompress {
                algorithm: Algorithm::Zstd,
                detail: e.to_string(),
            })?;
        if n != original_len {
            return Err(CompressionError::Integrity(format!(
                "zstd produced {n} bytes, expected {original_len}"
            )));
        }
        Ok(())
    }
}

/// Per-thread reusable zstd contexts. Creating a context per call costs
/// ~10 µs, which dominates page-sized (4 KiB) operations.
#[derive(Default)]
struct ZstdContexts {
    compressors: Vec<(i32, zstd::bulk::Compressor<'static>)>,
    decompressor: Option<zstd::bulk::Decompressor<'static>>,
}

impl ZstdContexts {
    fn compressor(&mut self, level: i32) -> std::io::Result<&mut zstd::bulk::Compressor<'static>> {
        let idx = match self.compressors.iter().position(|(l, _)| *l == level) {
            Some(i) => i,
            None => {
                self.compressors
                    .push((level, zstd::bulk::Compressor::new(level)?));
                self.compressors.len() - 1
            }
        };
        Ok(&mut self.compressors[idx].1)
    }
    fn decompressor(&mut self) -> std::io::Result<&mut zstd::bulk::Decompressor<'static>> {
        if self.decompressor.is_none() {
            self.decompressor = Some(zstd::bulk::Decompressor::new()?);
        }
        Ok(self.decompressor.as_mut().unwrap())
    }
}

thread_local! {
    static ZSTD_CTX: std::cell::RefCell<ZstdContexts> = std::cell::RefCell::new(ZstdContexts::default());
}

/// Self-describing compressed block with integrity metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompressedBlock {
    /// `None` = stored uncompressed because compression did not pay off.
    pub algorithm: Option<Algorithm>,
    pub original_len: usize,
    pub crc32: u32,
    pub payload: Box<[u8]>,
}

/// Fixed metadata cost charged per block in accounting (algorithm tag,
/// length, CRC, boxed-slice pointer/len).
pub const BLOCK_OVERHEAD_BYTES: usize = 32;

impl CompressedBlock {
    /// Compress `input`. If the result is not smaller than
    /// `input.len() * max_ratio_to_keep`, store raw instead.
    pub fn compress(
        codec: &dyn Codec,
        input: &[u8],
        max_ratio_to_keep: f64,
    ) -> Result<Self, CompressionError> {
        if input.len() > MAX_BLOCK_BYTES {
            return Err(CompressionError::TooLarge(input.len(), MAX_BLOCK_BYTES));
        }
        let crc32 = crc32fast::hash(input);
        let mut buf = Vec::new();
        codec.compress_into(input, &mut buf)?;
        let keep = (buf.len() as f64) < (input.len() as f64) * max_ratio_to_keep;
        if keep {
            Ok(Self {
                algorithm: Some(codec.algorithm()),
                original_len: input.len(),
                crc32,
                payload: buf.into_boxed_slice(),
            })
        } else {
            Ok(Self::raw(input))
        }
    }

    pub fn raw(input: &[u8]) -> Self {
        Self {
            algorithm: None,
            original_len: input.len(),
            crc32: crc32fast::hash(input),
            payload: input.into(),
        }
    }

    /// Decompress and verify length + CRC. On any failure, returns an error
    /// and never partially-valid data.
    pub fn decompress(&self, codec: &dyn Codec) -> Result<Vec<u8>, CompressionError> {
        let mut out = Vec::new();
        match self.algorithm {
            None => out.extend_from_slice(&self.payload),
            Some(a) => {
                if a != codec.algorithm() {
                    return Err(CompressionError::Integrity(format!(
                        "block is {a}, codec is {}",
                        codec.algorithm()
                    )));
                }
                codec.decompress_into(&self.payload, self.original_len, &mut out)?;
            }
        }
        if out.len() != self.original_len {
            return Err(CompressionError::Integrity("length mismatch".into()));
        }
        let crc = crc32fast::hash(&out);
        if crc != self.crc32 {
            return Err(CompressionError::Integrity(format!(
                "crc mismatch: stored {:08x}, got {crc:08x}",
                self.crc32
            )));
        }
        Ok(out)
    }

    /// Bytes this block occupies in memory, including fixed overhead.
    pub fn stored_bytes(&self) -> usize {
        self.payload.len() + BLOCK_OVERHEAD_BYTES
    }
}

pub fn codec_for(algorithm: Algorithm) -> Box<dyn Codec> {
    match algorithm {
        Algorithm::Lz4 => Box::new(Lz4Codec),
        Algorithm::Zstd => Box::new(ZstdCodec::default()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::datagen::{generate, DataKind};

    fn codecs() -> Vec<Box<dyn Codec>> {
        vec![
            Box::new(Lz4Codec),
            Box::new(ZstdCodec::new(1).unwrap()),
            Box::new(ZstdCodec::new(19).unwrap()),
        ]
    }

    #[test]
    fn roundtrip_all_kinds() {
        for kind in DataKind::ALL {
            let data = generate(kind, 4096 * 4, 7);
            for c in codecs() {
                let b = CompressedBlock::compress(c.as_ref(), &data, 0.95).unwrap();
                assert_eq!(
                    b.decompress(c.as_ref()).unwrap(),
                    data,
                    "{kind:?} {}",
                    c.label()
                );
            }
        }
    }

    #[test]
    fn random_data_is_stored_raw() {
        let data = generate(DataKind::Random, 4096, 1);
        let b = CompressedBlock::compress(&Lz4Codec, &data, 0.95).unwrap();
        assert_eq!(b.algorithm, None);
        assert_eq!(&*b.payload, &data[..]);
    }

    #[test]
    fn zero_page_compresses_well() {
        let data = vec![0u8; 4096];
        let b = CompressedBlock::compress(&ZstdCodec::default(), &data, 0.95).unwrap();
        assert!(b.payload.len() < 64, "{}", b.payload.len());
    }

    #[test]
    fn corruption_detected() {
        let data = generate(DataKind::Text, 4096, 3);
        for c in codecs() {
            let mut b = CompressedBlock::compress(c.as_ref(), &data, 0.95).unwrap();
            assert!(b.algorithm.is_some());
            let mid = b.payload.len() / 2;
            b.payload[mid] ^= 0x5a;
            assert!(b.decompress(c.as_ref()).is_err(), "{}", c.label());
        }
    }

    #[test]
    fn crc_tamper_detected() {
        let data = generate(DataKind::Text, 4096, 3);
        let mut b = CompressedBlock::compress(&Lz4Codec, &data, 0.95).unwrap();
        b.crc32 ^= 1;
        assert!(matches!(
            b.decompress(&Lz4Codec),
            Err(CompressionError::Integrity(_))
        ));
    }

    #[test]
    fn wrong_codec_rejected() {
        let data = generate(DataKind::Text, 4096, 3);
        let b = CompressedBlock::compress(&Lz4Codec, &data, 0.95).unwrap();
        assert!(b.decompress(&ZstdCodec::default()).is_err());
    }

    #[test]
    fn invalid_level() {
        assert!(ZstdCodec::new(0).is_err());
        assert!(ZstdCodec::new(20).is_err());
    }

    #[test]
    fn empty_input() {
        for c in codecs() {
            let b = CompressedBlock::compress(c.as_ref(), &[], 0.95).unwrap();
            assert!(b.decompress(c.as_ref()).unwrap().is_empty());
        }
    }
}
