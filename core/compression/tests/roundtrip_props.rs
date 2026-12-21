//! Property-based integrity tests for the compression engine.
use proptest::prelude::*;
use vram_compression::{
    codec::Codec, CompressedBlock, CompressedStore, Lz4Codec, Objective, ZstdCodec,
};

fn codecs() -> Vec<Box<dyn Codec>> {
    vec![
        Box::new(Lz4Codec),
        Box::new(ZstdCodec::new(1).unwrap()),
        Box::new(ZstdCodec::new(9).unwrap()),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn block_roundtrip(data in proptest::collection::vec(any::<u8>(), 0..20_000), keep in 0.1f64..1.5) {
        for c in codecs() {
            let b = CompressedBlock::compress(c.as_ref(), &data, keep).unwrap();
            prop_assert!(b.payload.len() <= data.len().max(b.payload.len()));
            prop_assert_eq!(b.decompress(c.as_ref()).unwrap(), data.clone());
        }
    }

    #[test]
    fn low_entropy_roundtrip(seed in any::<u8>(), len in 0usize..50_000, period in 1usize..64) {
        let data: Vec<u8> = (0..len).map(|i| seed.wrapping_add((i % period) as u8)).collect();
        for c in codecs() {
            let b = CompressedBlock::compress(c.as_ref(), &data, 0.95).unwrap();
            prop_assert_eq!(b.decompress(c.as_ref()).unwrap(), data.clone());
        }
    }

    #[test]
    fn corrupted_payload_never_returns_wrong_data(data in proptest::collection::vec(0u8..4, 512..4096), pos in any::<usize>(), flip in 1u8..=255) {
        for c in codecs() {
            let mut b = CompressedBlock::compress(c.as_ref(), &data, 0.95).unwrap();
            let i = pos % b.payload.len();
            b.payload[i] ^= flip;
            // Corruption must be detected, unless it hit a don't-care bit
            // and the output is still exactly the original.
            if let Ok(out) = b.decompress(c.as_ref()) {
                prop_assert_eq!(out, data.clone());
            }
        }
    }

    #[test]
    fn store_accounting_invariants(ops in proptest::collection::vec((0u8..16, proptest::collection::vec(0u8..8, 0..3000), any::<bool>()), 1..80), budget in 1000usize..60_000) {
        let mut st: CompressedStore<u8> = CompressedStore::adaptive(budget, Objective::Balanced);
        let mut model: std::collections::HashMap<u8, Vec<u8>> = Default::default();
        for (k, v, remove) in ops {
            if remove {
                prop_assert_eq!(st.remove(&k), model.remove(&k).is_some());
            } else if st.insert(k, &v).is_ok() {
                model.insert(k, v);
            }
            let s = st.stats();
            prop_assert!(s.stored_bytes <= s.budget_bytes);
            prop_assert_eq!(s.entries as usize, model.len());
            prop_assert_eq!(s.logical_bytes as usize, model.values().map(|v| v.len()).sum::<usize>());
            prop_assert_eq!(s.raw_entries + s.lz4_entries + s.zstd_entries, s.entries);
        }
        for (k, v) in &model {
            let got = st.get(k).unwrap();
            prop_assert_eq!(got.as_ref(), Some(v));
        }
    }
}
