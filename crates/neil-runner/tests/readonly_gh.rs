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
