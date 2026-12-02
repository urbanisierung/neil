//! Per-frame budgets of the UI view-model at 2000 sessions. `cargo bench -p neil-ui --bench
//! budgets` exits non-zero when one is exceeded (see docs/BENCHMARKS.md).
mod common;
use common::*;
use neil_ui::palette::search;
use neil_ui::view::{annotate_rows, fleet_rows_for, fleet_window_at, top_bar_for};
use std::time::{Duration, Instant};

fn median(mut f: impl FnMut(), n: usize) -> Duration {
    let mut v: Vec<Duration> = (0..n)
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed()
        })
        .collect();
    v.sort();
    v[n / 2]
}

fn main() {
    let cfg = cfg();
    let views = fleet(2000);
    let st = state_for(&views, &cfg);
    let items = palette_items(&views);
    let ms = Duration::from_millis;
    let checks = vec![
        // The frame budget (60 fps = 16 ms) minus the GUI toolkit: view-model gets 2 ms.
        (
            "frame view-model (rows+window+annotate+top bar) @2000",
            median(
                || {
                    let w = fleet_window_at(fleet_rows_for(&st), 800.0, st.fleet_top);
                    let mut rows = w.rows;
                    annotate_rows(&mut rows, &views, 0, &st.moved);
                    std::hint::black_box((rows, top_bar_for(&st)));
                },
                50,
            ),
            ms(2),
        ),
        (
            "palette search per keystroke @2000",
            median(
                || {
                    std::hint::black_box(search(&items, "refactor mod"));
                },
                30,
            ),
            ms(15),
        ),
    ];
    let mut bad = false;
    for (name, got, budget) in checks {
        let ok = got <= budget;
        bad |= !ok;
        println!(
            "{} {name}: {got:?} (budget {budget:?})",
            if ok { "ok  " } else { "FAIL" }
        );
    }
    if bad {
        std::process::exit(1);
    }
}
