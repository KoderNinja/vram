use criterion::{criterion_group, criterion_main, BenchmarkId, Criterion, Throughput};
use vram_compression::codec::Codec;
use vram_compression::datagen::{generate, DataKind};
use vram_compression::{Lz4Codec, ZstdCodec};

fn bench(c: &mut Criterion) {
    let codecs: Vec<Box<dyn Codec>> = vec![
        Box::new(Lz4Codec),
        Box::new(ZstdCodec::new(1).unwrap()),
        Box::new(ZstdCodec::new(3).unwrap()),
    ];
    for kind in DataKind::ALL {
        let page = generate(kind, 4096, 42);
        let mut g = c.benchmark_group(format!("page4k/{kind:?}"));
        g.throughput(Throughput::Bytes(page.len() as u64));
        for codec in &codecs {
            let mut out = Vec::with_capacity(8192);
            g.bench_with_input(
                BenchmarkId::new("compress", codec.label()),
                &page,
                |b, p| {
                    b.iter(|| {
                        codec
                            .compress_into(std::hint::black_box(p), &mut out)
                            .unwrap()
                    })
                },
            );
            let mut comp = Vec::new();
            codec.compress_into(&page, &mut comp).unwrap();
            let mut dec = Vec::with_capacity(4096);
            g.bench_with_input(
                BenchmarkId::new("decompress", codec.label()),
                &comp,
                |b, cp| {
                    b.iter(|| {
                        codec
                            .decompress_into(std::hint::black_box(cp), 4096, &mut dec)
                            .unwrap()
                    })
                },
            );
        }
        g.finish();
    }
}

criterion_group!(benches, bench);
criterion_main!(benches);
