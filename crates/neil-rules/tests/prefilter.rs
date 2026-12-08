//! The event-kind prefilter is only a necessary condition: filtered == unfiltered.
mod common;
use common::*;
use neil_core::{
    Light,
    config::{Config, effective_states, load_str},
};
use neil_rules::*;
use proptest::prelude::*;

const KINDS: [&str; 16] = [
    "vt.decision",
    "vt.blocked",
    "user.answered",
    "vt.decision_cleared",
    "vt.blocked_cleared",
    "vt.stall",
    "vt.activity",
    "vt.working",
    "vt.idle",
    "session.spawned",
    "session.failed",
    "session.exited",
    "session.terminated",
    "session.cloud_activity",
    "session.cloud_status",
    "nothing.matches",
];

fn evd(id: i64, kind: &str, state: &str) -> neil_core::Event {
    neil_core::Event {
        data: serde_json::json!({ "state": state }),
        ..ev(id, kind)
    }
}

fn configs() -> Vec<Config> {
    let example = load_str(include_str!("../benches/fixtures/neil.toml")).unwrap();
    // Not of the recognised shapes: must always be evaluated.
    let odd = load_str(
        "[[state]]\nname = \"a\"\nlight = \"red\"\nenter = 'event.kind == \"x\" || session.unread > 0'\n\
         [[state]]\nname = \"b\"\nlight = \"red\"\nenter = 'session.unread > 1'\n\
         [[state]]\nname = \"c\"\nlight = \"red\"\nenter = 'event.kind == \"vt.idle\" && session.unread > 3 || event.kind == \"vt.stall\"'\n\
         [[state]]\nname = \"d\"\nlight = \"red\"\nenter = 'event.kind == \"vt.idle\" ? true : false'\n",
    )
    .unwrap();
    vec![Config::default(), example, odd, cfg()]
}

#[test]
fn recogniser_accepts_only_the_known_shapes() {
    use neil_rules::state::kind_filter as f;
    let v = |a: &[&str]| Some(a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    assert_eq!(f(r#"event.kind == "a""#), v(&["a"]));
    assert_eq!(f(r#"event.kind == "a" && x.y == 1"#), v(&["a"]));
    assert_eq!(
        f(r#"(event.kind == "a" || event.kind == "b") && x"#),
        v(&["a", "b"])
    );
    assert_eq!(
        f(r#"event.kind == "a" || event.kind == "b""#),
        v(&["a", "b"])
    );
    for no in [
        r#"event.kind == "a" || x"#,
        r#"event.kind == "a" && x || y"#,
        r#"event.kind == "a" || event.kind == "b" && x"#,
        r#"event.kind == "a" && x ? 1 : 2"#,
        r#"x && event.kind == "a""#,
        r#"event.kind != "a""#,
        r#"!(event.kind == "a")"#,
        r#"(event.kind == "a" || x) && y"#,
        r#"event.kind == "a\"b""#,
        "",
    ] {
        assert_eq!(f(no), None, "{no}");
    }
}

/// Compiled once per test binary, not once per proptest case.
fn compiled() -> &'static Vec<(Rules, Vec<String>)> {
    static C: std::sync::OnceLock<Vec<(Rules, Vec<String>)>> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        configs()
            .into_iter()
            .map(|c| {
                let names = effective_states(&c)
                    .iter()
                    .map(|s| s.name.clone())
                    .collect();
                (Rules::compile(&c).unwrap(), names)
            })
            .collect()
    })
}

proptest! {
    #[test]
    fn prefiltered_equals_unfiltered(
        seq in proptest::collection::vec((0..KINDS.len(), 0..4usize), 1..40),
        unread in 0u32..6,
    ) {
        let states = ["working", "needs_me", "cloud_done", "a", "unknown"];
        for (r, names) in compiled() {
            let mut f = facts("working", Light::Green, 5);
            f.unread = unread;
            let mut cur = "unknown".to_string();
            for (i, (k, st)) in seq.iter().enumerate() {
                let e = evd(i as i64, KINDS[*k], ["cloud_done", "cloud_active", "cloud_busy", "x"][*st]);
                for from in states.iter().map(|s| s.to_string()).chain(names.iter().cloned()).chain([cur.clone()]) {
                    let a = r.states.step(&from, &e, &f).unwrap();
                    let b = r.states.step_unfiltered(&from, &e, &f).unwrap();
                    prop_assert_eq!(a, b);
                }
                cur = r.states.step(&cur, &e, &f).unwrap().to;
            }
        }
    }
}
