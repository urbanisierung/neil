//! The `approve` write: pinned argv, deny scan, readiness rule and the CAS path (head and
//! readiness re-read right before the write; skip when either changed).
use neil_core::RepoSlug;
use neil_runner::ready::{Facts, NotReady, not_ready};
use neil_runner::shape::{CommitSha, deny_scan_for};
use neil_runner::*;
use std::{collections::HashMap, sync::Mutex};

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
const OTHER: &str = "fedcba9876543210fedcba9876543210fedcba98";

fn repo() -> RepoSlug {
    "acme/api".parse().unwrap()
}
fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}
fn approve(head: &str) -> Shape {
    Shape::GhPrApprove {
        repo: repo(),
        number: 9,
        head: CommitSha::new(head).unwrap(),
    }
}

#[test]
fn approve_argv_is_pinned_and_passes_its_scan() {
    let r = approve(HEAD).render();
    assert_eq!(r.program(), "gh");
    assert_eq!(
        r.argv(),
        s(&[
            "api",
            "-X",
            "POST",
            "repos/acme/api/pulls/9/reviews",
            "--raw-field",
            "event=APPROVE",
            "--raw-field",
            &format!("commit_id={HEAD}"),
        ])
        .as_slice()
    );
    assert!(r.stdin().is_none());
    assert!(approve(HEAD).is_write());
    deny_scan(&r).unwrap();
}

#[test]
fn approve_scan_refuses_any_other_review() {
    let base = approve(HEAD).render().argv().to_vec();
    let mut bad = vec![];
    for (i, v) in [
        (5, "event=REQUEST_CHANGES"),
        (5, "event=COMMENT"),
        (7, "commit_id=abc"),
        (3, "repos/acme/api/pulls/9/merge"),
        (3, "repos/acme/api/pulls/0/reviews"),
        (2, "PUT"),
        (4, "--field"),
    ] {
        let mut a = base.clone();
        a[i] = v.into();
        bad.push(a);
    }
    let mut longer = base.clone();
    longer.extend(s(&["--raw-field", "body=hi"]));
    bad.push(longer);
    for a in bad {
        assert!(deny_scan_for("gh_pr_approve", "gh", &a).is_err(), "{a:?}");
    }
    // The same argv under another shape name is refused: only the pinned shapes may set a
    // method on `gh api`.
    assert!(deny_scan_for("gh_api_get", "gh", &base).is_err());
    assert!(deny_scan_for("gh_pr_view", "gh", &s(&["api", "--method=POST", "x"])).is_err());
}

#[test]
fn read_shapes_of_the_watch_are_read_only() {
    let l = Label::new("ready").unwrap();
    for sh in [
        Shape::GhPrListLabeled {
            repo: repo(),
            label: l,
        },
        Shape::GhPrChecksRequired {
            repo: repo(),
            number: 9,
        },
        Shape::GhPrReviews {
            repo: repo(),
            number: 9,
        },
        Shape::GhApiUser,
    ] {
        assert!(!sh.is_write(), "{}", sh.name());
        deny_scan(&sh.render()).unwrap();
    }
    // Default policy: read-only shapes allowed, approve refused.
    assert!(RunnerPolicy::read_only().allows("gh_pr_list_labeled"));
    assert!(RunnerPolicy::read_only().allows("gh_pr_list_open"));
    assert!(!RunnerPolicy::read_only().allows("gh_pr_approve"));
}

#[test]
fn label_rejects_flags_and_odd_text() {
    for ok in [
        "ready",
        "ready to merge",
        "area/ui",
        "v1.2",
        "needs:approve",
    ] {
        Label::new(ok).unwrap();
    }
    for bad in [
        "",
        "-x",
        "--repo=x",
        " lead",
        "a;b",
        "a\nb",
        "$(id)",
        &"x".repeat(51),
    ] {
        assert!(Label::new(bad).is_err(), "{bad:?}");
    }
}

fn ready_facts() -> Facts {
    Facts {
        state: "OPEN".into(),
        draft: false,
        mergeable: "MERGEABLE".into(),
        merge_state: "BLOCKED".into(), // a missing approval blocks too: not a reason
        review_decision: "REVIEW_REQUIRED".into(),
        required_checks: vec!["pass".into(), "skipping".into()],
        unresolved: 0,
    }
}

#[test]
fn readiness_rule() {
    assert!(not_ready(&ready_facts()).is_empty());
    let mut f = ready_facts();
    f.draft = true;
    f.mergeable = "CONFLICTING".into();
    f.merge_state = "BEHIND".into();
    f.required_checks = vec!["fail".into(), "pending".into(), "pass".into()];
    f.review_decision = "CHANGES_REQUESTED".into();
    f.unresolved = 2;
    assert_eq!(
        not_ready(&f),
        vec![
            NotReady::Draft,
            NotReady::Conflicts,
            NotReady::Behind,
            NotReady::ChecksFailing(1),
            NotReady::ChecksPending(1),
            NotReady::ChangesRequested,
            NotReady::Unresolved(2),
        ]
    );
    let mut f = ready_facts();
    f.mergeable = "UNKNOWN".into();
    assert_eq!(not_ready(&f), vec![NotReady::MergeUnknown]);
    let mut f = ready_facts();
    f.state = "MERGED".into();
    assert_eq!(not_ready(&f), vec![NotReady::NotOpen]);
    assert_eq!(ready::required_buckets("").unwrap(), Vec::<String>::new());
    assert!(ready::required_buckets("no required checks").is_err());
}

#[test]
fn mine_is_author_or_assignee() {
    let v: serde_json::Value = serde_json::json!({
        "author": {"login": "Octo"}, "assignees": [{"login": "cat"}]
    });
    assert!(ready::is_mine(&v, "octo"));
    assert!(ready::is_mine(&v, "CAT"));
    assert!(!ready::is_mine(&v, "dog"));
    assert!(!ready::is_mine(&v, ""));
}

// ---- CAS ------------------------------------------------------------------

#[derive(Default)]
struct Journal(Mutex<HashMap<(String, String), Vec<WriteState>>>);
impl WriteJournal for Journal {
    fn record(&self, op: &str, key: &str, st: &WriteState) {
        self.0
            .lock()
            .unwrap()
            .entry((op.into(), key.into()))
            .or_default()
            .push(st.clone());
    }
    fn last(&self, op: &str, key: &str) -> Option<WriteState> {
        self.0
            .lock()
            .unwrap()
            .get(&(op.into(), key.into()))
            .and_then(|v| v.last().cloned())
    }
}

fn runner() -> Runner<MockExec> {
    Runner::new(
        MockExec::new(),
        RunnerPolicy::with_writes(&["gh_pr_approve"]).unwrap(),
        Redactor::default(),
    )
}
fn op(head: &str) -> WriteOp {
    WriteOp {
        name: "approve".into(),
        shape: approve(head),
        verify: Verify::GhPrApprovedBy {
            login: "me".into(),
            head: head.into(),
        },
        expect: Precondition::ApproveReady {
            head: head.into(),
            me: "me".into(),
        },
    }
}
fn view(head: &str, author: &str, mergeable: &str) -> String {
    serde_json::json!({
        "state": "OPEN", "isDraft": false, "mergeable": mergeable,
        "mergeStateStatus": "BLOCKED", "reviewDecision": "REVIEW_REQUIRED",
        "headRefOid": head, "author": {"login": author}
    })
    .to_string()
}
const CHECKS_OK: &str = r#"[{"name":"ci","bucket":"pass"}]"#;
const THREADS_OK: &str = r#"{"data":{"repository":{"pullRequest":{"reviewThreads":{"nodes":[{"isResolved":true,"isOutdated":false}]}}}}}"#;
fn reviews(login: &str, head: &str) -> String {
    serde_json::json!({"latestReviews": [
        {"author": {"login": login}, "state": "APPROVED", "commit": {"oid": head}}
    ]})
    .to_string()
}

#[tokio::test]
async fn approve_happy_path_writes_once_and_verifies() {
    let r = runner();
    r.exec()
        .ok("gh_pr_view", &view(HEAD, "alice", "MERGEABLE"))
        .ok("gh_pr_checks_required", CHECKS_OK)
        .ok("gh_pr_threads", THREADS_OK)
        .ok("gh_pr_approve", "{}")
        .ok("gh_pr_reviews", &reviews("me", HEAD));
    let j = Journal::default();
    assert_eq!(r.write(op(HEAD), &j).await, WriteOutcome::Verified);
    assert_eq!(r.exec().count("gh_pr_approve"), 1);
    // Verified ⇒ a second request does not write again.
    assert_eq!(r.write(op(HEAD), &j).await, WriteOutcome::Verified);
    assert_eq!(r.exec().count("gh_pr_approve"), 1);
}

#[tokio::test]
async fn head_moved_is_skipped_and_nothing_written() {
    let r = runner();
    r.exec()
        .ok("gh_pr_view", &view(OTHER, "alice", "MERGEABLE"));
    let j = Journal::default();
    let out = r.write(op(HEAD), &j).await;
    assert!(
        matches!(&out, WriteOutcome::Failed { reason } if reason.contains("head changed")),
        "{out:?}"
    );
    assert_eq!(r.exec().count("gh_pr_approve"), 0);
}

#[tokio::test]
async fn not_ready_any_more_is_skipped() {
    let r = runner();
    r.exec()
        .ok("gh_pr_view", &view(HEAD, "alice", "CONFLICTING"))
        .ok(
            "gh_pr_checks_required",
            r#"[{"name":"ci","bucket":"fail"}]"#,
        )
        .ok("gh_pr_threads", THREADS_OK);
    let out = r.write(op(HEAD), &Journal::default()).await;
    assert!(
        matches!(&out, WriteOutcome::Failed { reason }
            if reason.contains("merge conflicts") && reason.contains("failing")),
        "{out:?}"
    );
    assert_eq!(r.exec().count("gh_pr_approve"), 0);
}

#[tokio::test]
async fn own_pr_is_never_approved() {
    let r = runner();
    r.exec().ok("gh_pr_view", &view(HEAD, "Me", "MERGEABLE"));
    let out = r.write(op(HEAD), &Journal::default()).await;
    assert!(matches!(out, WriteOutcome::Failed { .. }), "{out:?}");
    assert_eq!(r.exec().count("gh_pr_approve"), 0);
}

#[tokio::test]
async fn mismatched_pins_are_refused_before_any_read() {
    let r = runner();
    let mut o = op(HEAD);
    o.expect = Precondition::ApproveReady {
        head: OTHER.into(),
        me: "me".into(),
    };
    assert!(matches!(
        r.write(o, &Journal::default()).await,
        WriteOutcome::Failed { .. }
    ));
    let mut o = op(HEAD);
    o.verify = Verify::GhPrApprovedBy {
        login: "".into(),
        head: HEAD.into(),
    };
    o.expect = Precondition::ApproveReady {
        head: HEAD.into(),
        me: "".into(),
    };
    assert!(matches!(
        r.write(o, &Journal::default()).await,
        WriteOutcome::Failed { .. }
    ));
    assert!(r.exec().calls().is_empty());
}

#[tokio::test]
async fn approve_not_enabled_by_policy_is_refused() {
    let r = Runner::new(
        MockExec::new(),
        RunnerPolicy::read_only(),
        Redactor::default(),
    );
    assert!(matches!(
        r.write(op(HEAD), &Journal::default()).await,
        WriteOutcome::Failed { .. }
    ));
    assert!(r.exec().calls().is_empty());
}

#[tokio::test]
async fn unconfirmed_write_is_not_repeated() {
    let r = runner();
    r.exec()
        .ok("gh_pr_view", &view(HEAD, "alice", "MERGEABLE"))
        .ok("gh_pr_checks_required", "")
        .ok("gh_pr_threads", THREADS_OK)
        .ok("gh_pr_approve", "{}")
        .ok("gh_pr_reviews", &reviews("someone", HEAD))
        .ok("gh_pr_reviews", &reviews("someone", HEAD));
    let j = Journal::default();
    assert!(matches!(
        r.write(op(HEAD), &j).await,
        WriteOutcome::Failed { .. }
    ));
    assert!(matches!(
        r.write(op(HEAD), &j).await,
        WriteOutcome::NeedsHuman { .. }
    ));
    assert_eq!(r.exec().count("gh_pr_approve"), 1);
}
