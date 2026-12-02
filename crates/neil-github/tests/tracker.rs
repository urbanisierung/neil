use neil_github::*;

fn snap() -> PrSnapshot {
    let mut s = parse_pr_view(include_str!("fixtures/pr_view.json")).unwrap();
    s.checks = "pending".into();
    s
}
fn kinds(v: Vec<(String, serde_json::Value)>) -> Vec<String> {
    v.into_iter().map(|(k, _)| k).collect()
}

#[test]
fn first_sight_and_no_change() {
    let mut s = snap();
    assert_eq!(kinds(to_tracker_event(None, &s)), ["pr.seen"]);
    assert!(to_tracker_event(Some(&s), &s).is_empty());
    s.checks = "failure".into();
    assert_eq!(
        kinds(to_tracker_event(None, &s)),
        ["pr.seen", "pr.checks_failed"]
    );
}

#[test]
fn diff_events() {
    let p = snap();
    let mut c = p.clone();
    c.checks = "failure".into();
    c.review_decision = Some("CHANGES_REQUESTED".into());
    c.comments = 5;
    c.head_sha = "new".into();
    let ev = to_tracker_event(Some(&p), &c);
    assert_eq!(
        kinds(ev.clone()),
        [
            "pr.pushed",
            "pr.checks_failed",
            "pr.changes_requested",
            "pr.commented"
        ]
    );
    assert_eq!(ev[0].1["number"], 42);
    assert_eq!(ev[3].1["new"], 3);
    let mut d = c.clone();
    d.checks = "success".into();
    d.review_decision = Some("APPROVED".into());
    d.approved = true;
    d.auto_merge = true;
    assert_eq!(
        kinds(to_tracker_event(Some(&c), &d)),
        ["pr.checks_passed", "pr.approved", "pr.auto_merge_enabled"]
    );
    let mut m = d.clone();
    m.state = "MERGED".into();
    assert_eq!(kinds(to_tracker_event(Some(&d), &m)), ["pr.merged"]);
}
