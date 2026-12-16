//! Chart prepare + layout (renderer-free) at 10k points.
use criterion::{Criterion, criterion_group, criterion_main};
use neil_ui::chart::{Axis, Chart, Kind, Theme, layout, prepare};
use std::hint::black_box;

fn pts(n: usize, k: usize) -> Vec<(f64, f64)> {
    (0..n)
        .map(|i| (i as f64 * 60.0, ((i * 7919 + k * 31) % 1000) as f64))
        .collect()
}
fn chart(kind: Kind, series: usize) -> Chart {
    (0..series).fold(Chart::new("b", "bench", kind, Axis::Time, "ms"), |c, k| {
        c.series(format!("s{k}"), pts(10_000, k))
    })
}

fn bench(c: &mut Criterion) {
    let line = chart(Kind::Line, 1);
    let area = chart(Kind::Area, 3);
    c.bench_function("chart/prepare_10k", |b| {
        b.iter(|| black_box(prepare(line.clone())))
    });
    c.bench_function("chart/layout_line_10k_900x160", |b| {
        b.iter(|| black_box(layout(&line, 900.0, 160.0, Theme::Dark)))
    });
    c.bench_function("chart/layout_area_3x10k_900x160", |b| {
        b.iter(|| black_box(layout(&area, 900.0, 160.0, Theme::Dark)))
    });
}
criterion_group!(benches, bench);
criterion_main!(benches);
