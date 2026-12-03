mod common;
use common::*;
use neil_core::Light;
use neil_rules::*;
use proptest::prelude::*;

#[test]
fn needs_me_enter_exit() {
    let sm = StateMachine::compile(&cfg()).unwrap();
    let f = facts("", Light::Unknown, 0);
    let t = sm.step("working", &ev(1, "vt.decision"), &f).unwrap();
    assert_eq!(
        (t.to.as_str(), t.rule.as_str()),
        ("needs_me", "needs_me.enter")
    );
    let t = sm.step("needs_me", &ev(2, "user.answered"), &f).unwrap();
    assert_eq!(t.to, "unknown");
    assert_eq!(sm.light_of("needs_me"), Light::Red);
    assert_eq!(sm.light_of("nope"), Light::Unknown);
}

/// A prompt answered directly in the terminal leaves the live screen without `user.answered`:
/// `vt.decision_cleared` must take the session out of needs-you as well.
#[test]
fn needs_me_exits_on_decision_cleared() {
    let sm = StateMachine::compile(&cfg()).unwrap();
    let f = facts("", Light::Unknown, 0);
    let t = sm
        .step("needs_me", &ev(2, "vt.decision_cleared"), &f)
        .unwrap();
    assert_eq!(
        (t.to.as_str(), t.rule.as_str()),
        ("unknown", "needs_me.exit")
    );
    assert_ne!(sm.light_of(&t.to), Light::Red);
    // replay: decision, cleared in the terminal, activity → working (green), not red
    let evs: Vec<_> = ["vt.decision", "vt.decision_cleared", "vt.activity"]
        .iter()
        .enumerate()
        .map(|(i, k)| ev(i as i64, k))
        .collect();
    let (s, l, _) = sm.replay(&evs, &f).unwrap();
    assert_eq!((s.as_str(), l), ("working", Light::Green));
    // other states ignore it (no exit of their own fires on it)
    let t = sm
        .step("working", &ev(3, "vt.decision_cleared"), &f)
        .unwrap();
    assert_eq!(t.to, "working");
}

#[test]
fn ordering_precedence_first_rule_wins() {
    let mut c = cfg();
    let mut dup = c.state[0].clone();
    dup.name = "second".into();
    c.state.push(dup);
    let sm = StateMachine::compile(&c).unwrap();
    let t = sm
        .step(
            "working",
            &ev(1, "vt.decision"),
            &facts("", Light::Unknown, 0),
        )
        .unwrap();
    assert_eq!(t.to, "needs_me");
}

#[test]
fn replay_is_fold_of_step() {
    let sm = StateMachine::compile(&cfg()).unwrap();
    let f = facts("", Light::Unknown, 0);
    let evs: Vec<_> = [
        "session.spawned",
        "vt.activity",
        "vt.decision",
        "user.answered",
        "vt.activity",
    ]
    .iter()
    .enumerate()
    .map(|(i, k)| ev(i as i64, k))
    .collect();
    let mut cur = "unknown".to_string();
    for e in &evs {
        cur = sm.step(&cur, e, &f).unwrap().to;
    }
    let (s, l, trace) = sm.replay(&evs, &f).unwrap();
    assert_eq!(s, cur);
    assert_eq!((s.as_str(), l), ("working", Light::Green));
    assert_eq!(trace.len(), 5);
}

#[test]
fn erroring_expr_is_false_and_explained() {
    let mut c = cfg();
    c.state[0].enter = "event.data.missing.deep == 1".into();
    let rules = Rules::compile(&c).unwrap();
    let f = facts("", Light::Unknown, 0);
    let t = rules
        .states
        .step("working", &ev(1, "vt.activity"), &f)
        .unwrap();
    assert_eq!(t.to, "working"); // other rules still match
    let x = explain(&rules, &[ev(1, "vt.activity")], &f);
    assert!(x.considered.iter().any(|c| c.result.is_err()));
}

#[test]
fn all_rules_erroring_fails_closed() {
    let mut c = cfg();
    c.state.truncate(1);
    c.state[0].enter = "nonexistent_var == 1".into();
    c.state[0].exit = None;
    let sm = StateMachine::compile(&c).unwrap();
    let t = sm
        .step("needs_me", &ev(1, "x"), &facts("", Light::Unknown, 0))
        .unwrap();
    assert_eq!(t.to, "unknown");
}

#[test]
fn undefined_var_is_error_not_panic() {
    let e = Expr::compile("zzz.a == 1").unwrap();
    assert!(e.eval_bool(&Vars::new()).is_err());
    assert!(Expr::compile("1 +").is_err());
    assert!(compile_check("event.kind ==").is_err());
}

proptest! {
    #[test]
    fn replay_never_panics(kinds in proptest::collection::vec(".{0,20}", 0..20)) {
        let sm = StateMachine::compile(&cfg()).unwrap();
        let evs: Vec<_> = kinds.iter().enumerate().map(|(i, k)| ev(i as i64, k)).collect();
        prop_assert!(sm.replay(&evs, &facts("", Light::Unknown, 0)).is_ok());
    }
}

mod context_usage {
    use neil_rules::ContextUsage;

    #[test]
    fn no_report_falls_back_to_estimate() {
        let u = ContextUsage::resolve(None, Some(42)).unwrap();
        assert_eq!(
            (u.percent, u.is_estimate, u.label().as_str()),
            (42, true, "~42%")
        );
        assert!(ContextUsage::resolve(None, None).is_none());
    }

    #[test]
    fn report_is_canonical_regardless_of_recency() {
        // Newer or older than the status line: the report wins, no "~".
        for status in [Some(55), Some(10), None] {
            let u = ContextUsage::resolve(Some(30), status).unwrap();
            assert_eq!(
                (u.percent, u.is_estimate, u.label().as_str()),
                (30, false, "30%")
            );
        }
    }
}

#[test]
fn rules_see_context_as_a_plain_percent() {
    let mut f = facts("", Light::Unknown, 0);
    f.context = Some(ContextUsage {
        percent: 80,
        is_estimate: true,
    });
    let e = Expr::compile("session.context_pct > 50").unwrap();
    assert!(e.eval_bool(&f.vars()).unwrap());
}
