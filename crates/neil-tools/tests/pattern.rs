use neil_tools::{ArgPattern, Verdict, pattern::check};

fn p(s: &str) -> ArgPattern {
    ArgPattern::parse(s).unwrap()
}
fn a(s: &str) -> Vec<String> {
    s.split_whitespace().map(String::from).collect()
}

#[test]
fn literal_matches_exactly() {
    assert!(p("pr list").matches(&a("pr list")));
    assert!(!p("pr list").matches(&a("pr list --web")));
    assert!(!p("pr list").matches(&a("pr")));
}

#[test]
fn trailing_star_matches_rest_including_none() {
    let q = p("pr view *");
    assert!(q.matches(&a("pr view")));
    assert!(q.matches(&a("pr view 12 --json title")));
    assert!(!q.matches(&a("pr merge 12")));
}

#[test]
fn middle_star_matches_one() {
    let q = p("get * -n prod");
    assert!(q.matches(&a("get pods -n prod")));
    assert!(!q.matches(&a("get pods svc -n prod")));
}

#[test]
fn deny_wins_and_empty_allow_denies() {
    let allow = [p("pr *")];
    let deny = [p("pr merge *")];
    assert_eq!(check(&allow, &deny, &a("pr view 1")), Verdict::Allowed);
    assert!(matches!(
        check(&allow, &deny, &a("pr merge 1")),
        Verdict::Denied(_)
    ));
    assert!(matches!(check(&[], &[], &a("pr view")), Verdict::Denied(_)));
    assert!(matches!(
        check(&allow, &[], &a("issue list")),
        Verdict::Denied(_)
    ));
}

#[test]
fn rejects_bad_patterns() {
    for bad in [
        "", "  ", "pr;rm", "pr view*", "a && b", "$(x)", "a|b", "x:y",
    ] {
        assert!(ArgPattern::parse(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn nul_argument_denied() {
    let allow = [p("*")];
    assert!(matches!(
        check(&allow, &[], &["a\0b".to_string()]),
        Verdict::Denied(_)
    ));
}

#[test]
fn literal_prefix() {
    assert_eq!(p("pr view *").literal_prefix(), &a("pr view")[..]);
    assert_eq!(p("get * x").literal_prefix(), &a("get")[..]);
}
