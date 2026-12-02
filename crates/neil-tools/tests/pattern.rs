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
    assert!(q.matches(&a("pr view 12 34")));
    assert!(!q.matches(&a("pr merge 12")));
    // `*` never matches a flag…
    assert!(!q.matches(&a("pr view 12 --json title")));
    // …unless the author names it or opts in with a trailing `**`.
    assert!(p("pr view * --json *").matches(&a("pr view 12 --json title")));
    assert!(p("pr view **").matches(&a("pr view 12 --json title")));
    assert!(p("pr view **").matches(&a("pr view")));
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
        "", "  ", "pr;rm", "pr view*", "a && b", "$(x)", "a|b", "x:y", "a ** b", "a***",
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

fn allowed(allow: &[&str], deny: &[&str], argv: &str) -> bool {
    let allow: Vec<_> = allow.iter().map(|s| p(s)).collect();
    let deny: Vec<_> = deny.iter().map(|s| p(s)).collect();
    check(&allow, &deny, &a(argv)) == Verdict::Allowed
}

#[test]
fn star_does_not_admit_flags() {
    let al = ["pr view *", "log *"];
    assert!(allowed(&al, &[], "pr view 42"));
    for bad in [
        "pr view 42 -w",
        "pr view --web 42",
        "pr view 42 --web=true",
        "log --output=/tmp/x",
        "log -p",
        "pr view 42 --",
    ] {
        assert!(!allowed(&al, &[], bad), "{bad}");
    }
    // A lone `-` (stdin) is an operand.
    assert!(allowed(&al, &[], "log -"));
    // Middle `*` too.
    assert!(!p("get * -n prod").matches(&a("get --all -n prod")));
}

#[test]
fn deny_flag_matches_anywhere_in_any_form() {
    // Allow `pr view **` so only the deny decides.
    let al = ["pr view **"];
    let de = ["pr view * --web"];
    assert!(allowed(&al, &de, "pr view 42 --json title"));
    for bad in [
        "pr view 42 --web",
        "pr view --web 42",
        "pr view 42 --web=true",
        "pr view 42 --web --comments",
        "pr view 42 --comments --web",
        "pr view --we 42",
        "pr view 42 -- --web",
    ] {
        assert!(!allowed(&al, &de, bad), "{bad}");
    }
    // The documented example: narrow allow + deny closes every bypass, including the
    // `-w` alias the deny pattern cannot know about.
    let al = ["pr view *"];
    for bad in [
        "pr view --web 42",
        "pr view 42 -w",
        "pr view 42 --web=true",
        "pr view 42 --web --comments",
    ] {
        assert!(!allowed(&al, &de, bad), "{bad}");
    }
    assert!(allowed(&al, &de, "pr view 42"));
}

#[test]
fn deny_short_flags_in_clusters_and_values() {
    let al = ["**"];
    assert!(!allowed(&al, &["-w"], "pr view -cw 1"));
    assert!(!allowed(&al, &["-w"], "pr view -w"));
    assert!(
        allowed(&al, &["-w"], "pr view --web"),
        "long flag is not -w"
    );
    let de = ["get * -n kube-system"];
    for bad in [
        "get pods -n kube-system",
        "get -n kube-system pods",
        "get pods -nkube-system",
        "get pods -n=kube-system",
        "get pods -An kube-system",
    ] {
        assert!(!allowed(&al, &de, bad), "{bad}");
    }
    assert!(allowed(&al, &de, "get pods -n default"));
    // Positional prefix still has to match.
    assert!(allowed(&al, &de, "describe pods -n kube-system"));
}

#[test]
fn deny_flag_only_pattern_applies_everywhere() {
    let al = ["log **", "show **"];
    let de = ["--output"];
    assert!(!allowed(&al, &de, "log --output=/tmp/x"));
    assert!(!allowed(&al, &de, "show HEAD --output /tmp/x"));
    assert!(allowed(&al, &de, "log --oneline"));
}

#[test]
fn double_dash_ends_options_for_allow() {
    let q = p("grep * -- *");
    assert!(q.matches(&a("grep foo -- -file-starting-with-dash")));
    assert!(!q.matches(&a("grep --exec x -- y")));
    // `--` itself is only matched by a literal `--` (or `**`).
    assert!(!p("grep *").matches(&a("grep -- -x")));
    assert!(p("grep **").matches(&a("grep -- -x")));
}

#[test]
fn deny_without_flags_is_positional_and_wide() {
    let de = [p("pr merge *")];
    assert!(de[0].matches_deny(&a("pr merge --admin 1")));
    assert!(!de[0].matches_deny(&a("pr view 1")));
    assert_eq!(p("pr view * --web").positional_prefix(), &a("pr view")[..]);
    assert!(p("--output").positional_prefix().is_empty());
}
