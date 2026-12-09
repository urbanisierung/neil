//! Budget: rules attention over 2000 sessions (8.7 ms measured). `cargo bench -p neil-rules
//! --bench budgets` exits non-zero when it is over (see docs/BENCHMARKS.md).
use neil_core::{Light, SessionId, config::load_str};
use neil_rules::{Rules, SessionFacts};
use std::time::{Duration, Instant};

fn facts(i: usize, state: &str) -> SessionFacts {
    SessionFacts {
        id: format!("s{i}").parse::<SessionId>().unwrap(),
        repo: Some(format!("acme/repo{}", i % 20)),
        status: "running".into(),
        state: state.into(),
        light: Light::Green,
        age_secs: (i as u64 * 37) % 4000,
        unread: (i % 4) as u32,
        context: Some(neil_rules::ContextUsage {
            percent: (i % 100) as u8,
            is_estimate: false,
        }),
        blocked_children: 0,
    }
}

fn main() {
    let cfg = load_str(include_str!("fixtures/neil.toml")).unwrap();
    let r = Rules::compile(&cfg).unwrap();
    let states = ["working", "needs_me", "stalled", "pending", "done"];
    let fleet: Vec<_> = (0..2000).map(|i| facts(i, states[i % 5])).collect();
    let run = || {
        fleet
            .iter()
            .map(|s| r.attention(s).unwrap().len())
            .sum::<usize>()
    };
    run();
    let mut v: Vec<Duration> = (0..15)
        .map(|_| {
            let t = Instant::now();
            std::hint::black_box(run());
            t.elapsed()
        })
        .collect();
    v.sort();
    let (got, budget) = (v[v.len() / 2], Duration::from_millis(13));
    let ok = got <= budget;
    println!(
        "| rules attention (2000 sessions) | {got:?} | {budget:?} | {} |",
        if ok { "ok" } else { "OVER" }
    );
    if !ok {
        std::process::exit(1);
    }
}
