use neil_core::RepoSlug;
use neil_runner::shape::{ISSUE_LIST_FIELDS, ISSUE_VIEW_FIELDS};
use neil_runner::*;

fn repo() -> RepoSlug {
    "acme/widgets".parse().unwrap()
}
fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

#[test]
fn issue_list_argv() {
    let r = Shape::GhIssueList {
        repo: repo(),
        assigned_to_me: false,
    }
    .render();
    assert_eq!(r.program(), "gh");
    assert_eq!(
        r.argv(),
        s(&[
            "issue",
            "list",
            "-R",
            "acme/widgets",
            "--state",
            "open",
            "--limit",
            "50",
            "--json",
            ISSUE_LIST_FIELDS
        ])
    );
    let r = Shape::GhIssueList {
        repo: repo(),
        assigned_to_me: true,
    }
    .render();
    let mut want = s(&[
        "issue",
        "list",
        "-R",
        "acme/widgets",
        "--state",
        "open",
        "--limit",
        "50",
        "--json",
        ISSUE_LIST_FIELDS,
    ]);
    want.extend(s(&["--assignee", "@me"]));
    assert_eq!(r.argv(), want);
}

#[test]
fn issue_view_argv() {
    let r = Shape::GhIssueView {
        repo: repo(),
        number: 12,
    }
    .render();
    assert_eq!(r.program(), "gh");
    assert_eq!(
        r.argv(),
        s(&[
            "issue",
            "view",
            "12",
            "-R",
            "acme/widgets",
            "--json",
            ISSUE_VIEW_FIELDS
        ])
    );
}

#[test]
fn names_and_read_only() {
    for (sh, n) in [
        (
            Shape::GhIssueList {
                repo: repo(),
                assigned_to_me: true,
            },
            "gh_issue_list",
        ),
        (
            Shape::GhIssueView {
                repo: repo(),
                number: 1,
            },
            "gh_issue_view",
        ),
    ] {
        assert_eq!(sh.name(), n);
        assert!(Shape::NAMES.contains(&n));
        assert!(!Shape::WRITE_NAMES.contains(&n));
        assert!(!sh.is_write());
        assert!(sh.validate().is_ok());
    }
}

#[test]
fn validate_rejects_bad_input() {
    let v = Shape::GhIssueView {
        repo: repo(),
        number: 0,
    };
    assert!(v.validate().is_err());
    if let Ok(bad) = "-x/y".parse::<RepoSlug>() {
        assert!(
            Shape::GhIssueView {
                repo: bad.clone(),
                number: 1
            }
            .validate()
            .is_err()
        );
        assert!(
            Shape::GhIssueList {
                repo: bad,
                assigned_to_me: false
            }
            .validate()
            .is_err()
        );
    }
    if let Ok(bad) = ".x/y".parse::<RepoSlug>() {
        assert!(
            Shape::GhIssueList {
                repo: bad,
                assigned_to_me: false
            }
            .validate()
            .is_err()
        );
    }
}

#[test]
fn review_rounds_is_read_only_graphql() {
    let sh = Shape::GhPrReviewRounds {
        repo: repo(),
        number: 9,
    };
    assert!(!sh.is_write());
    assert_eq!(sh.name(), "gh_pr_review_rounds");
    sh.validate().unwrap();
    let r = sh.render();
    assert_eq!(r.program(), "gh");
    let a = r.argv();
    assert_eq!(&a[..3], s(&["api", "graphql", "--raw-field"]).as_slice());
    assert!(
        a[3].starts_with("query=query{viewer{login} repository(owner:\"acme\",name:\"widgets\")")
    );
    assert!(!a.iter().any(|x| x == "-X" || x == "POST"));
    assert!(!Shape::WRITE_NAMES.contains(&"gh_pr_review_rounds"));
    deny_scan(&r).unwrap();
}
