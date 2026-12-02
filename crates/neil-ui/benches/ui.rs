//! Per-frame UI view-model work: rail rows, window, annotate, filter, top bar, palette.
mod common;
use common::*;
use criterion::{BenchmarkId, Criterion, black_box, criterion_group, criterion_main};
use neil_board::{BoardFilter, BoardInput, build};
use neil_core::LightRank;
use neil_ui::fleet_html;
use neil_ui::palette::{score, search};
use neil_ui::view::{
    annotate_rows, filter_board, fleet_rows_for, fleet_window_at, top_bar_for, visible_ids,
};

const SIZES: [usize; 3] = [20, 200, 2000];

fn frame(c: &mut Criterion) {
    let cfg = cfg();
    let rank = LightRank::default_rank();
    for n in SIZES {
        let views = fleet(n);
        let st = state_for(&views, &cfg);
        let mut g = c.benchmark_group("ui");
        g.bench_function(BenchmarkId::new("board_build", n), |b| {
            b.iter(|| {
                black_box(build(&BoardInput {
                    cfg: &cfg,
                    rank: &rank,
                    sessions: &views,
                    now: 0,
                    filter: BoardFilter::default(),
                }))
            })
        });
        g.bench_function(BenchmarkId::new("fleet_rows_for", n), |b| {
            b.iter(|| black_box(fleet_rows_for(&st)))
        });
        g.bench_function(BenchmarkId::new("fleet_window_at", n), |b| {
            b.iter_batched(
                || fleet_rows_for(&st),
                |r| black_box(fleet_window_at(r, 800.0, Some(n / 3))),
                criterion::BatchSize::SmallInput,
            )
        });
        g.bench_function(BenchmarkId::new("frame_rows_window_annotate", n), |b| {
            b.iter(|| {
                let w = fleet_window_at(fleet_rows_for(&st), 800.0, st.fleet_top);
                let mut rows = w.rows;
                annotate_rows(&mut rows, &views, 0, &st.moved);
                black_box(rows)
            })
        });
        g.bench_function(BenchmarkId::new("top_bar", n), |b| {
            b.iter(|| black_box(top_bar_for(&st)))
        });
        g.bench_function(BenchmarkId::new("visible_ids", n), |b| {
            b.iter(|| black_box(visible_ids(&st)))
        });
        g.bench_function(BenchmarkId::new("filter_board", n), |b| {
            b.iter(|| black_box(filter_board(&st.all, "repo7 refactor")))
        });
        g.bench_function(BenchmarkId::new("fleet_html_full", n), |b| {
            b.iter(|| black_box(fleet_html(&st.board, st.selected.as_ref())))
        });
        g.finish();
    }
}

fn palette(c: &mut Criterion) {
    let mut g = c.benchmark_group("palette");
    g.bench_function("score_one", |b| {
        b.iter(|| black_box(score("rfm mod", "session 1234: refactor module 12")))
    });
    for n in SIZES {
        let items = palette_items(&fleet(n));
        for q in ["", "refactor", "s mod 3"] {
            g.bench_function(BenchmarkId::new(format!("search/{q:?}"), n), |b| {
                b.iter(|| black_box(search(&items, q)))
            });
        }
    }
    g.finish();
}

criterion_group!(benches, frame, palette);
criterion_main!(benches);
