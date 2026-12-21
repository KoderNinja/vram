//! V-RAM compression engine.
//!
//! This crate compresses *buffers the caller owns*. It never reads other
//! processes' memory and never touches OS paging. It is used for:
//! * benchmarking algorithms on page-sized data (`bench`),
//! * a budgeted in-process compressed store (`store`) that applications or
//!   future V-RAM components can use as a compressed cache tier,
//! * adaptive algorithm selection (`adaptive`).
//!
//! Integrity: every block stores the CRC32 of its original bytes and its
//! original length; decompression verifies both before returning data.
//! Blocks that do not shrink enough are stored raw, so compression can never
//! make a block larger than `original + header`.

pub mod adaptive;
pub mod bench;
pub mod codec;
pub mod cputime;
pub mod datagen;
pub mod store;

pub use adaptive::{AdaptiveSelector, Objective};
pub use codec::{Algorithm, Codec, CompressedBlock, CompressionError, Lz4Codec, ZstdCodec};
pub use store::{CompressedStore, StoreStats};
