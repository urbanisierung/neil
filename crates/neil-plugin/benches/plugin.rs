//! Per-event overhead of the plugin host (see docs/PLUGINS.md, docs/BENCHMARKS.md).
mod common;
use common::*;
use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;

fn bench(c: &mut Criterion) {
    let dir = tempfile::tempdir().unwrap();
    let h = host(dir.path(), 1 << 20);
    let ev = event("tick");
    let other = event("other");
    // What the orchestrator pays when no plugin wants the kind.
    c.bench_function("plugin/wants miss", |b| {
        b.iter(|| black_box(h.wants(black_box("other"))))
    });
    c.bench_function("plugin/dispatch miss", |b| {
        b.iter(|| h.dispatch(other.clone()))
    });
    // What the orchestrator pays per event a plugin wants: a non-blocking try_send.
    c.bench_function("plugin/dispatch hit (caller side)", |b| {
        b.iter(|| h.dispatch(ev.clone()));
        round_trip(&h, 1);
    });
    // End to end: queue hop + wasm call + bookkeeping, per event, batches of 1000.
    c.bench_function("plugin/on-event round trip x1000", |b| {
        b.iter(|| round_trip(&h, 1000))
    });
}

criterion_group!(benches, bench);
criterion_main!(benches);
