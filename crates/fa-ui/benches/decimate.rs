use criterion::{criterion_group, criterion_main, Criterion};
use fa_ui::decimate::decimate;
use std::hint::black_box;

fn bench(c: &mut Criterion) {
    let mut g = c.benchmark_group("decimate_1000_columns");
    for n in [100_000usize, 1_000_000] {
        let xs: Vec<f64> = (0..n).map(|i| i as f64 * 0.007).collect();
        let ys: Vec<f32> = (0..n).map(|i| (i * 7919 % 1000) as f32).collect();
        let range = (0.0, xs[n - 1]);
        g.bench_function(format!("{n}"), |b| {
            b.iter(|| decimate(black_box(&xs), black_box(&ys), range, 1000))
        });
    }
}

criterion_group!(benches, bench);
criterion_main!(benches);
