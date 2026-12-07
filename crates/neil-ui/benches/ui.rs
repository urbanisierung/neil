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
                    user_groups: &[],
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
        // Relevance rail with facts, both group modes (docs/design/sidebar-relevance.md).
        let mut rel = state_for(&views, &cfg);
        rel.rail_px = 800.0;
        rel.rail = std::sync::Arc::new(neil_ui::rail::facts(
            &views,
            &Default::default(),
            &Default::default(),
            1_000_000,
        ));
        rel.rail_now = 1_000_000;
        rel.relevance = Some(neil_ui::rail::Relevance::default());
        g.bench_function(BenchmarkId::new("fleet_rows_for_relevance_repo", n), |b| {
            b.iter(|| black_box(fleet_rows_for(&rel)))
        });
        rel.group_by = neil_ui::rail::GroupBy::Status;
        g.bench_function(
            BenchmarkId::new("fleet_rows_for_relevance_status", n),
            |b| b.iter(|| black_box(fleet_rows_for(&rel))),
        );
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
        // The 1 Hz board read: is the new read a change? Ages one second older and still
        // printed the same, the common idle case (the whole fleet is compared).
        let aged = |d: u64| -> Vec<_> {
            views
                .iter()
                .cloned()
                .map(|mut v| {
                    v.facts.age_secs = 3600 + v.facts.age_secs % 60 + d;
                    v
                })
                .collect()
        };
        let (read, older) = (aged(0), aged(1));
        g.bench_function(BenchmarkId::new("board_read_diff", n), |b| {
            b.iter(|| {
                black_box(
                    neil_ui::model::same_views(&read, &older)
                        || neil_ui::model::same_shown_views(&read, &older),
                )
            })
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

/// Search everything: a realistic corpus (2 000 PRs, 5 000 Feed events, 3 000 summaries,
/// 2 000 learnings) and one keystroke's query, as the palette runs it off-thread.
fn search_everything(c: &mut Criterion) {
    use neil_ui::search_all::{Doc, Kind, search};
    let words = [
        "fix", "flaky", "login", "test", "refactor", "parser", "cache", "retry", "deploy",
        "review", "rename", "helper", "bump", "docs", "clippy", "release", "queue", "limits",
        "migrate", "auth",
    ];
    let text = |i: usize, n: usize| {
        (0..n)
            .map(|k| words[(i * 7 + k * 13 + k * k) % words.len()])
            .collect::<Vec<_>>()
            .join(" ")
    };
    let mut docs = vec![];
    for i in 0..12_000usize {
        let (kind, n) = match i % 12 {
            0..=1 => (Kind::Pr, 6),
            2..=6 => (Kind::Feed, 5),
            7..=9 => (Kind::Diary, 8),
            _ => (Kind::Learning, 12),
        };
        docs.push(Doc::new(
            kind,
            &text(i, 5),
            "acme/api",
            &format!("#{i}"),
            i as i64,
            &text(i + 1, n * 4),
        ));
    }
    let mut g = c.benchmark_group("search_all");
    for q in ["lo", "login", "flaky test", "refactor parser", "zzqq"] {
        g.bench_function(BenchmarkId::new("12k_docs", q), |b| {
            b.iter(|| black_box(search(black_box(&docs), q, &|| false)))
        });
    }
    g.bench_function("build_12k_docs", |b| {
        b.iter(|| {
            black_box(Doc::new(
                Kind::Feed,
                &text(3, 5),
                "acme/api",
                "#3",
                3,
                &text(4, 20),
            ))
        })
    });
    g.finish();
}

/// The rail with 500 sessions: the search index (built off-thread), a key press in the
/// filter, the rows and the visible window.
fn rail_500(c: &mut Criterion) {
    let cfg = cfg();
    let views = fleet(500);
    let st = state_for(&views, &cfg);
    let idx = neil_ui::rail_search::index(&views, &st.all, |_| Some("last output line".into()));
    let mut g = c.benchmark_group("rail500");
    g.bench_function("search_index_build", |b| {
        b.iter(|| {
            black_box(neil_ui::rail_search::index(&views, &st.all, |_| {
                Some("last output line".into())
            }))
        })
    });
    for q in ["repo7", "rfm 3"] {
        g.bench_function(format!("search_filter/{q}"), |b| {
            b.iter(|| black_box(neil_ui::rail_search::filter(&st.all, q, &idx)))
        });
    }
    g.bench_function("fleet_rows_for", |b| {
        b.iter(|| black_box(fleet_rows_for(&st)))
    });
    g.bench_function("fleet_window_at", |b| {
        b.iter_batched(
            || fleet_rows_for(&st),
            |r| black_box(fleet_window_at(r, 800.0, Some(150))),
            criterion::BatchSize::SmallInput,
        )
    });
    g.finish();
}

criterion_group!(benches, frame, palette, search_everything, rail_500);
criterion_main!(benches);
