//! CEL rule evaluation per event / per session.
use criterion::{Criterion, criterion_group, criterion_main};
use neil_core::{Event, Light, SessionId, config::load_str};
use neil_rules::{Rules, SessionFacts};
use std::hint::black_box;
use time::OffsetDateTime;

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

fn ev(id: i64, kind: &str) -> Event {
    Event {
        id,
        session_id: "s1".parse().unwrap(),
        ts: OffsetDateTime::UNIX_EPOCH,
        kind: kind.into(),
        data: serde_json::json!({"line": "Do you want to proceed?", "n": 3}),
    }
}

fn rules(c: &mut Criterion) {
    // Fixed fixture (a copy of the example config): doc edits to examples/ must not move numbers.
    let cfg = load_str(include_str!("fixtures/neil.toml")).unwrap();
    let r = Rules::compile(&cfg).unwrap();
    // Every expression is in the compile cache: what a reload costs.
    c.bench_function("rules/compile_example_config", |b| {
        b.iter(|| black_box(Rules::compile(&cfg).unwrap()))
    });
    // The cache is emptied first: what the first compile costs (parsing every expression).
    c.bench_function("rules/compile_example_config_cold", |b| {
        b.iter(|| {
            neil_rules::clear_compile_cache();
            black_box(Rules::compile(&cfg).unwrap())
        })
    });
    let f = facts(1, "working");
    let e = ev(1, "vt.decision");
    c.bench_function("rules/state_step_per_event", |b| {
        b.iter(|| black_box(r.states.step("working", &e, &f).unwrap()))
    });
    c.bench_function("rules/attention_per_session", |b| {
        b.iter(|| black_box(r.attention(&f).unwrap()))
    });
    let states = ["working", "needs_me", "stalled", "pending", "done"];
    let fleet: Vec<_> = (0..2000).map(|i| facts(i, states[i % 5])).collect();
    c.bench_function("rules/attention_2000_sessions", |b| {
        b.iter(|| {
            fleet
                .iter()
                .map(|s| r.attention(s).unwrap().len())
                .sum::<usize>()
        })
    });
    let kinds = [
        "vt.activity",
        "vt.decision",
        "user.answered",
        "vt.stall",
        "session.spawned",
    ];
    let events: Vec<_> = (0..1000).map(|i| ev(i, kinds[i as usize % 5])).collect();
    c.bench_function("rules/replay_1000_events", |b| {
        b.iter(|| black_box(r.states.replay(&events, &f).unwrap()))
    });
    if let Some(q) = r.queue_names().first().map(|s| s.to_string()) {
        c.bench_function("rules/queue_2000_sessions", |b| {
            b.iter(|| black_box(r.queue(&q, &fleet).unwrap()))
        });
    }
}

criterion_group!(benches, rules);
criterion_main!(benches);
