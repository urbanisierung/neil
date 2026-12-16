//! Board build (grouping, trees, sorting, needs-me queue) at fleet sizes.
use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use neil_board::{BoardFilter, BoardInput, Overlay, SessionView, build};
use neil_core::{Light, LightRank, config::load_str};
use neil_rules::{AttentionHit, SessionFacts};
use std::hint::black_box;

pub fn fleet(n: usize) -> Vec<SessionView> {
    let lights = [
        Light::Green,
        Light::Red,
        Light::Yellow,
        Light::Grey,
        Light::Pending,
    ];
    let states = ["working", "needs_me", "stalled", "done", "pending"];
    (0..n)
        .map(|i| {
            let k = i % 5;
            SessionView {
                facts: SessionFacts {
                    id: format!("s{i:05}").parse().unwrap(),
                    repo: Some(format!("acme/repo{}", i % 20)),
                    status: "running".into(),
                    state: states[k].into(),
                    light: lights[k],
                    age_secs: (i as u64 * 37) % 4000,
                    unread: (i % 3) as u32,
                    context: Some(neil_rules::ContextUsage {
                        percent: (i % 100) as u8,
                        is_estimate: false,
                    }),
                    blocked_children: 0,
                },
                // every 10th session is a parent of the next nine
                parent: (i % 10 != 0).then(|| format!("s{:05}", i - i % 10).parse().unwrap()),
                title: format!("session {i}: refactor module {}", i % 37),
                overlay: Overlay::default(),
                prs: vec![],
                archived: i % 50 == 49,
                profile: "default".into(),
                cloud_session_id: None,
                location: Default::default(),
                agent: Default::default(),
                discovered: false,
                subagents: vec![],
                branch: None,
                status_child: false,
                last_change: 0,
                last_seen: None,
                work_dir: None,
                checkout: None,
                clone_plan: None,
                attention: if k == 1 {
                    vec![AttentionHit {
                        name: "decision".into(),
                        priority: 100,
                        notify: vec![],
                    }]
                } else {
                    vec![]
                },
            }
        })
        .collect()
}

fn board(c: &mut Criterion) {
    let cfg = load_str(include_str!("../../../examples/neil.toml")).unwrap();
    let rank = LightRank::default_rank();
    let mut g = c.benchmark_group("board/build");
    for n in [20usize, 200, 2000] {
        let s = fleet(n);
        g.bench_with_input(BenchmarkId::from_parameter(n), &s, |b, s| {
            b.iter(|| {
                black_box(build(&BoardInput {
                    cfg: &cfg,
                    user_groups: &[],
                    rank: &rank,
                    sessions: s,
                    now: 0,
                    filter: BoardFilter::default(),
                }))
            })
        });
    }
    g.finish();
}

criterion_group!(benches, board);
criterion_main!(benches);
