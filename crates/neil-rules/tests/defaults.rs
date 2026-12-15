mod common;
use common::*;
use neil_core::{
    Event, Light,
    config::{Config, default_attention, default_states, load_str},
};
use neil_rules::*;

fn evd(id: i64, kind: &str, data: serde_json::Value) -> Event {
    Event {
        data,
        ..ev(id, kind)
    }
}

/// Fresh user: the config the setup writer produces defines no rules.
fn step(r: &Rules, cur: &str, e: &Event) -> String {
    r.states
        .step(cur, e, &facts(cur, Light::Unknown, 0))
        .unwrap()
        .to
}

fn hits(r: &Rules, state: &str, light: Light) -> Vec<AttentionHit> {
    r.attention(&facts(state, light, 0)).unwrap()
}

#[test]
fn default_config_gets_states_and_attention() {
    let r = Rules::compile(&Config::default()).unwrap();
    let n = serde_json::json!({});
    assert_eq!(
        step(&r, "working", &evd(1, "vt.decision", n.clone())),
        "needs_me"
    );
    assert_eq!(
        step(&r, "working", &evd(1, "vt.blocked", n.clone())),
        "needs_me"
    );
    assert_eq!(
        step(&r, "needs_me", &evd(2, "vt.working", n.clone())),
        "working"
    );
    assert_eq!(step(&r, "working", &evd(2, "vt.idle", n.clone())), "idle");
    assert_eq!(
        step(&r, "working", &evd(2, "vt.stall", n.clone())),
        "stalled"
    );
    assert_eq!(
        step(
            &r,
            "working",
            &evd(3, "session.exited", serde_json::json!({"code": 0}))
        ),
        "done"
    );
    // an error exit: the session's status is already `failed` when the event is seen
    let failed = neil_rules::SessionFacts {
        status: "failed".into(),
        ..facts("working", Light::Unknown, 0)
    };
    let e = evd(3, "session.exited", serde_json::json!({"code": 1}));
    assert_eq!(r.states.step("working", &e, &failed).unwrap().to, "failed");
    // a stop the user asked for is never `failed`, whatever the exit code
    assert_eq!(step(&r, "working", &e), "done");
    assert_eq!(
        step(&r, "working", &evd(3, "session.terminated", n)),
        "terminated"
    );
    assert_eq!(r.states.light_of("needs_me"), Light::Red);
    for (st, name) in [("needs_me", "needs_me"), ("failed", "failed")] {
        let h = hits(&r, st, Light::Red);
        assert_eq!(h.len(), 1, "{st}");
        assert_eq!(
            (h[0].name.as_str(), h[0].notify.clone()),
            (name, vec!["os".to_string()])
        );
    }
    // a finished turn (idle) and a stall do not notify by default; a user rule still can
    for st in [
        "working",
        "idle",
        "stalled",
        "done",
        "terminated",
        "pending",
    ] {
        assert!(hits(&r, st, Light::Grey).is_empty(), "{st}");
    }
}

#[test]
fn configured_rules_replace_defaults_independently() {
    // states only: attention still defaults
    let c = load_str("[[state]]\nname='x'\nlight='red'\nenter='event.kind==\"a\"'\n").unwrap();
    let r = Rules::compile(&c).unwrap();
    assert_eq!(step(&r, "", &ev(1, "vt.decision")), "");
    assert_eq!(hits(&r, "needs_me", Light::Red).len(), 1);
    // attention only: states still default
    let c = load_str("[[attention]]\nname='n'\nwhen='false'\n").unwrap();
    let r = Rules::compile(&c).unwrap();
    assert_eq!(step(&r, "", &ev(1, "vt.decision")), "needs_me");
    assert!(hits(&r, "needs_me", Light::Red).is_empty());
    // the example config compiles on its own rules
    let ex = cfg();
    assert_eq!(
        step(&Rules::compile(&ex).unwrap(), "", &ev(1, "vt.blocked")),
        "needs_me"
    );
}

#[test]
fn embedded_defaults_compile() {
    assert!(!default_states().is_empty() && !default_attention().is_empty());
    let c = Config {
        state: default_states(),
        attention: default_attention(),
        ..Config::default()
    };
    StateMachine::compile(&c).unwrap();
    Rules::compile(&c).unwrap();
}

#[test]
fn cloud_activity_moves_rows_with_built_in_and_custom_states() {
    let stale = serde_json::json!({"state": "cloud_stale"});
    let one = |cfg: &Config| {
        let r = Rules::compile(cfg).unwrap();
        let e = evd(1, "session.cloud_activity", stale.clone());
        let s = r
            .states
            .step("discovered", &e, &facts("discovered", Light::Grey, 0))
            .unwrap();
        let light = r.states.light_of(&s.to);
        (s.to, light)
    };
    assert_eq!(
        one(&Config::default()),
        ("cloud_stale".to_string(), Light::Grey)
    );
    let custom =
        load_str("[[state]]\nname = \"mine\"\nlight = \"red\"\nenter = 'event.kind == \"x\"'\n")
            .unwrap();
    assert_eq!(one(&custom), ("cloud_stale".to_string(), Light::Grey));
}

#[test]
fn a_waiting_cloud_session_needs_you_with_the_default_rules() {
    let r = Rules::compile(&Config::default()).unwrap();
    let e = evd(
        1,
        "session.cloud_status",
        serde_json::json!({"state": "cloud_waiting"}),
    );
    assert_eq!(step(&r, "cloud_busy", &e), "cloud_waiting");
    let h = hits(&r, "cloud_waiting", Light::Red);
    assert!(h.iter().any(|a| a.name == "needs_me"), "{h:?}");
    // a busy or idle cloud session does not
    assert!(hits(&r, "cloud_busy", Light::Green).is_empty());
    assert!(hits(&r, "cloud_idle", Light::Blue).is_empty());
}
