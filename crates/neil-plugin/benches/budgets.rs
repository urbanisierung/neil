//! Plugin host budgets. `cargo bench -p neil-plugin --bench budgets` exits non-zero when
//! one is exceeded (see docs/BENCHMARKS.md).
mod common;
use common::*;
use std::time::{Duration, Instant};

fn median(mut f: impl FnMut() -> Duration, n: usize) -> Duration {
    let mut v: Vec<Duration> = (0..n).map(|_| f()).collect();
    v.sort();
    v[n / 2]
}

fn per_call(n: u32, mut f: impl FnMut()) -> Duration {
    let t = Instant::now();
    for _ in 0..n {
        f();
    }
    t.elapsed() / n
}

fn main() {
    let dir = tempfile::tempdir().unwrap();
    let h = host(dir.path(), 1 << 20);
    let ev = event("tick");
    let miss = event("other");
    round_trip(&h, 1000); // warm up
    let us = Duration::from_micros;
    let checks = [
        (
            "dispatch, no plugin wants the kind (caller side)",
            median(|| per_call(10_000, || h.dispatch(miss.clone())), 15),
            us(2),
        ),
        (
            "dispatch, one plugin wants it (caller side, try_send)",
            median(
                || {
                    let d = per_call(1000, || h.dispatch(ev.clone()));
                    round_trip(&h, 1);
                    d
                },
                15,
            ),
            us(20),
        ),
        (
            "on-event end to end per event (queue hop + wasm call)",
            median(|| round_trip(&h, 1000), 15),
            us(200),
        ),
    ];
    // Loading from the precompiled cache (what every start after the first pays).
    drop(h);
    let t = Instant::now();
    let h2 = host(dir.path(), 16);
    let load = t.elapsed();
    drop(h2);
    let mut failed = false;
    for (name, got, budget) in checks.iter().chain([&(
        "start with cached .cwasm (1 plugin)",
        load,
        Duration::from_millis(250),
    )]) {
        let ok = got <= budget;
        failed |= !ok;
        println!(
            "{} {name}: {got:?} (budget {budget:?})",
            if ok { "ok  " } else { "OVER" }
        );
    }
    if failed {
        std::process::exit(1);
    }
}
