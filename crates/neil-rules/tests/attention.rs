mod common;
use common::*;
use neil_core::Light;
use neil_rules::*;

#[test]
fn priority_sort_and_queue_order() {
    let mut c = cfg();
    c.attention.push(neil_core::config::Attention {
        name: "low".into(),
        when: "true".into(),
        priority: 5,
        notify: vec![],
    });
    c.queue.push(neil_core::config::Queue {
        name: "newest".into(),
        filter: "true".into(),
        order: "newest".into(),
    });
    c.queue.push(neil_core::config::Queue {
        name: "prio".into(),
        filter: "true".into(),
        order: "priority".into(),
    });
    let r = Rules::compile(&c).unwrap();
    let red = facts("needs_me", Light::Red, 10);
    let hits = r.attention(&red).unwrap();
    assert_eq!(
        hits.iter().map(|h| h.name.as_str()).collect::<Vec<_>>(),
        ["decision", "low"]
    );
    let mut a = facts("needs_me", Light::Red, 100);
    a.id = "a".parse().unwrap();
    let mut b = facts("needs_me", Light::Red, 5);
    b.id = "b".parse().unwrap();
    let mut g = facts("working", Light::Green, 500);
    g.id = "g".parse().unwrap();
    let all = [b.clone(), g.clone(), a.clone()];
    let ids = |v: Vec<neil_core::SessionId>| v.iter().map(|i| i.to_string()).collect::<Vec<_>>();
    assert_eq!(ids(r.queue("needs-me", &all).unwrap()), ["a", "b"]);
    assert_eq!(ids(r.queue("newest", &all).unwrap()), ["b", "a", "g"]);
    assert_eq!(ids(r.queue("prio", &all).unwrap()), ["a", "b", "g"]);
    assert!(r.queue("zzz", &all).is_err());
}
