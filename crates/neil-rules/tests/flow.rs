mod common;
use common::*;
use neil_core::Light;
use neil_rules::*;
use serde_json::json;

#[test]
fn stage_pick_problems_light() {
    let fe = FlowEngine::compile(&cfg()).unwrap();
    let r = fe
        .evaluate(
            "pr",
            &json!({"review_requested": true, "approved": false, "checks": "success"}),
        )
        .unwrap();
    assert_eq!((r.stage.as_str(), r.light), ("review", Light::Green));
    let r = fe
        .evaluate(
            "pr",
            &json!({"review_requested": false, "approved": false, "checks": "failure"}),
        )
        .unwrap();
    assert_eq!(r.stage, "draft");
    assert_eq!(
        r.problems,
        vec![Problem {
            name: "checks_failed".into(),
            light: Light::Red
        }]
    );
    assert_eq!(r.light, Light::Red);
    assert!(fe.evaluate("nope", &json!({})).is_err());
}

#[test]
fn worst_light_uses_custom_rank() {
    let mut c = cfg();
    c.flow
        .get_mut("pr")
        .unwrap()
        .problems
        .push(neil_core::config::Problem {
            name: "slow".into(),
            when: "true".into(),
            light: Light::Yellow,
        });
    c.light.rank = [
        Light::Yellow,
        Light::Red,
        Light::Blue,
        Light::Unknown,
        Light::Pending,
        Light::Green,
        Light::Grey,
    ]
    .to_vec();
    let fe = FlowEngine::compile(&c).unwrap();
    let r = fe.evaluate("pr", &json!({"checks": "failure"})).unwrap();
    assert_eq!(r.light, Light::Yellow);
}
