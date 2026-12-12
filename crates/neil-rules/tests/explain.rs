mod common;
use common::*;
use neil_core::Light;
use neil_rules::*;

#[test]
fn golden_display() {
    let r = Rules::compile(&cfg()).unwrap();
    let evs = [ev(1, "session.spawned"), ev(2, "vt.decision")];
    let x = explain(&r, &evs, &facts("", Light::Unknown, 7));
    assert_eq!(x.state, "needs_me");
    let want = "\
state: needs_me (red)
trace:
  #1 unknown -> pending via pending.enter [event.kind == \"session.spawned\"]
  #2 pending -> needs_me via needs_me.enter [event.kind == \"vt.decision\" || event.kind == \"vt.blocked\"]
attention:
  decision (priority 100) notify=os
queues: needs-me
considered:
  needs_me.enter = true [event.kind == \"vt.decision\" || event.kind == \"vt.blocked\"]
";
    assert_eq!(x.to_string(), want);
}
