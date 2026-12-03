use neil_github::*;

#[test]
fn parse_view_golden() {
    let s = parse_pr_view(include_str!("fixtures/pr_view.json")).unwrap();
    assert_eq!(
        s,
        PrSnapshot {
            number: 42,
            url: "https://github.com/acme/api/pull/42".into(),
            state: "OPEN".into(),
            is_draft: false,
            review_decision: Some("REVIEW_REQUIRED".into()),
            review_requested: true,
            approved: false,
            checks: "none".into(),
            auto_merge: false,
            mergeable: Some("MERGEABLE".into()),
            head_sha: "0123456789abcdef0123456789abcdef01234567".into(),
            comments: 2,
            title: String::new(),
            additions: None,
            deletions: None,
            head_ref: None,
            checks_failing: None,
        }
    );
    let s = parse_pr_view(include_str!("fixtures/pr_view_approved_am.json")).unwrap();
    assert!(s.approved && s.auto_merge && s.is_draft && !s.review_requested);
    assert!(parse_pr_view("{}").is_err());
    assert!(parse_pr_view("not json").is_err());
}

#[test]
fn parse_checks_golden() {
    assert_eq!(
        parse_checks(include_str!("fixtures/pr_checks.json")).unwrap(),
        "failure"
    );
    assert_eq!(
        parse_checks(r#"[{"bucket":"pass"},{"bucket":"pending"}]"#).unwrap(),
        "pending"
    );
    assert_eq!(
        parse_checks(r#"[{"bucket":"pass"},{"bucket":"skipping"}]"#).unwrap(),
        "success"
    );
    assert_eq!(parse_checks("[]").unwrap(), "none");
    assert_eq!(parse_checks("").unwrap(), "none");
    assert!(parse_checks("{}").is_err());
}

#[test]
fn parse_view_new_fields() {
    let s = parse_pr_view(
        r#"{"number":1,"state":"OPEN","autoMergeRequest":null,"title":"Fix it","additions":12,"deletions":3,"headRefName":"feat/x"}"#,
    )
    .unwrap();
    assert_eq!(s.title, "Fix it");
    assert_eq!((s.additions, s.deletions), (Some(12), Some(3)));
    assert_eq!(s.head_ref.as_deref(), Some("feat/x"));
    assert_eq!(s.checks_failing, None);
    let s = parse_pr_view(
        r#"{"number":1,"state":"OPEN","autoMergeRequest":null,"headRefName":"","additions":0}"#,
    )
    .unwrap();
    assert_eq!(
        (s.title.as_str(), s.additions, s.deletions),
        ("", Some(0), None)
    );
    assert_eq!(s.head_ref, None);
}

#[test]
fn old_stored_snapshot_deserializes() {
    let old = r#"{"number":7,"url":"u","state":"OPEN","is_draft":false,"review_decision":null,"review_requested":false,"approved":false,"checks":"none","auto_merge":false,"mergeable":null,"head_sha":"abc","comments":0}"#;
    let s: PrSnapshot = serde_json::from_str(old).unwrap();
    assert_eq!(s.number, 7);
    assert_eq!(s.title, "");
    assert_eq!(
        (s.additions, s.deletions, s.head_ref, s.checks_failing),
        (None, None, None, None)
    );
}

#[test]
fn parse_checks_detail_counts() {
    let d = |j| parse_checks_detail(j).unwrap();
    assert_eq!(d(include_str!("fixtures/pr_checks.json")).0, "failure");
    assert!(d(include_str!("fixtures/pr_checks.json")).1.unwrap() >= 1);
    assert_eq!(
        d(r#"[{"bucket":"fail"},{"bucket":"cancel"},{"bucket":"pass"},{"bucket":"fail"}]"#),
        ("failure".into(), Some(3))
    );
    assert_eq!(
        d(r#"[{"bucket":"pass"},{"bucket":"pending"}]"#),
        ("pending".into(), Some(0))
    );
    assert_eq!(d("[]"), ("none".into(), None));
    assert_eq!(d(""), ("none".into(), None));
    assert!(parse_checks_detail("{}").is_err());
}
