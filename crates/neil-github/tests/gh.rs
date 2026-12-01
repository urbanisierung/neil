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
