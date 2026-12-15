use neil_core::RepoSlug;
use neil_runner::*;
use std::{collections::HashMap, sync::Mutex};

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
impl Journal {
    fn history(&self) -> Vec<WriteState> {
        self.0
            .lock()
            .unwrap()
            .values()
            .next()
            .cloned()
            .unwrap_or_default()
    }
}

fn repo() -> RepoSlug {
    "acme/api".parse().unwrap()
}
fn runner() -> Runner<MockExec> {
    Runner::new(
        MockExec::new(),
        RunnerPolicy::with_writes(&["gh_pr_comment", "gh_pr_auto_merge"]).unwrap(),
        Redactor::default(),
    )
}
const BODY: &str = "LGTM, ready for review.\n";
fn comment_op() -> WriteOp {
    WriteOp {
        name: "pr_comment".into(),
        shape: Shape::GhPrComment {
            repo: repo(),
            number: 5,
            body: Body::new(BODY).unwrap(),
        },
        verify: Verify::GhPrLastCommentMatches {
            sha256: body_sha256(BODY),
        },
        expect: Precondition::CommentCount(1),
    }
}
fn am_op() -> WriteOp {
    WriteOp {
        name: "enable_auto_merge".into(),
        shape: Shape::GhPrAutoMerge {
            repo: repo(),
            number: 5,
            head: neil_runner::shape::CommitSha::new(&"a".repeat(40)).unwrap(),
        },
        verify: Verify::GhPrAutoMergeEnabled,
        expect: Precondition::ApprovedAndGreen {
            without_review: false,
        },
    }
}
const VIEW_1: &str = r#"{"headRefOid":"abc","comments":[{"body":"x"}],"autoMergeRequest":null,"reviewDecision":"APPROVED"}"#;
const PASS: &str = r#"[{"name":"ci","bucket":"pass"},{"name":"docs","bucket":"skipping"}]"#;
const VIEW_AM: &str =
    r#"{"headRefOid":"abc","comments":[],"autoMergeRequest":{"mergeMethod":"SQUASH"}}"#;
fn last(body: &str) -> String {
    serde_json::json!({"comments":[{"body":"x"},{"body":body}]}).to_string()
}

#[tokio::test]
async fn happy_path_comment() {
    let r = runner();
    r.exec()
        .ok("gh_pr_view", VIEW_1)
        .ok("gh_pr_comment", "")
        .ok("gh_pr_last_comment", &last("LGTM, ready for review."));
    let j = Journal::default();
    assert_eq!(r.write(comment_op(), &j).await, WriteOutcome::Verified);
    assert_eq!(r.exec().count("gh_pr_comment"), 1);
    assert_eq!(
        j.history(),
        vec![
            WriteState::Writing,
            WriteState::Checking,
            WriteState::Verified
        ]
    );
    // Body via stdin, never argv.
    let c = r
        .exec()
        .calls()
        .into_iter()
        .find(|c| c.shape() == "gh_pr_comment")
        .unwrap();
    assert_eq!(c.stdin(), Some(BODY.as_bytes()));
    assert!(c.argv().iter().all(|a| !a.contains("LGTM")));
    // Idempotent: verified op is not re-executed.
    assert_eq!(r.write(comment_op(), &j).await, WriteOutcome::Verified);
    assert_eq!(r.exec().count("gh_pr_comment"), 1);
}

#[tokio::test]
async fn happy_path_auto_merge() {
    let r = runner();
    r.exec()
        .ok("gh_pr_view", VIEW_1)
        .ok("gh_pr_view", VIEW_AM)
        .ok("gh_pr_checks", PASS)
        .ok("gh_pr_auto_merge", "");
    let j = Journal::default();
    assert_eq!(r.write(am_op(), &j).await, WriteOutcome::Verified);
    let c = r
        .exec()
        .calls()
        .into_iter()
        .find(|c| c.shape() == "gh_pr_auto_merge")
        .unwrap();
    assert!(c.argv().contains(&"--auto".to_string()));
}

#[tokio::test]
async fn precondition_mismatch_executes_nothing() {
    let r = runner();
    r.exec()
        .ok("gh_pr_view", r#"{"comments":[],"autoMergeRequest":{}}"#);
    let j = Journal::default();
    assert!(matches!(
        r.write(comment_op(), &j).await,
        WriteOutcome::Failed { .. }
    ));
    assert!(matches!(
        r.write(am_op(), &j).await,
        WriteOutcome::Failed { .. }
    ));
    assert_eq!(
        r.exec().count("gh_pr_comment") + r.exec().count("gh_pr_auto_merge"),
        0
    );
    // Precondition read error also fails closed with no write.
    let r = runner();
    r.exec().script("gh_pr_view", Err(RunnerError::Timeout));
    assert!(matches!(
        r.write(comment_op(), &Journal::default()).await,
        WriteOutcome::Failed { .. }
    ));
    assert_eq!(r.exec().count("gh_pr_comment"), 0);
}

#[tokio::test]
async fn verify_mismatch_fails() {
    let r = runner();
    r.exec()
        .ok("gh_pr_view", VIEW_1)
        .ok("gh_pr_comment", "")
        .ok("gh_pr_last_comment", &last("someone else"));
    let j = Journal::default();
    assert!(matches!(
        r.write(comment_op(), &j).await,
        WriteOutcome::Failed { .. }
    ));
    // Exec ran: outcome unsure => journal Unknown; a second call never re-executes.
    assert_eq!(j.history().last(), Some(&WriteState::Unknown));
    assert!(matches!(
        r.write(comment_op(), &j).await,
        WriteOutcome::NeedsHuman { .. }
    ));
    assert_eq!(r.exec().count("gh_pr_comment"), 1);
}

#[tokio::test]
async fn verify_uses_unredacted_body_and_refusal_keeps_unsure_state() {
    let body = "deploy token: abc123 rotated";
    let r = runner();
    r.exec()
        .ok("gh_pr_view", VIEW_1)
        .ok("gh_pr_comment", "")
        .ok("gh_pr_last_comment", &last(body));
    let op = WriteOp {
        verify: Verify::GhPrLastCommentMatches {
            sha256: body_sha256(body),
        },
        shape: Shape::GhPrComment {
            repo: repo(),
            number: 5,
            body: Body::new(body).unwrap(),
        },
        ..comment_op()
    };
    assert_eq!(
        r.write(op, &Journal::default()).await,
        WriteOutcome::Verified
    );
    // A policy refusal must not overwrite an unsure journal entry.
    let j = Journal::default();
    let op = am_op();
    j.record(&op.name, &op.key(), &WriteState::Writing);
    let ro = Runner::new(
        MockExec::new(),
        RunnerPolicy::default(),
        Redactor::default(),
    );
    assert!(matches!(
        ro.write(op.clone(), &j).await,
        WriteOutcome::Failed { .. }
    ));
    assert_eq!(j.last(&op.name, &op.key()), Some(WriteState::Writing));
}

#[tokio::test]
async fn verify_error_is_needs_human_and_stays_checking() {
    let r = runner();
    r.exec()
        .ok("gh_pr_view", VIEW_1)
        .script("gh_pr_comment", Err(RunnerError::Timeout));
    r.exec()
        .script("gh_pr_last_comment", Err(RunnerError::Io("network".into())));
    let j = Journal::default();
    assert!(matches!(
        r.write(comment_op(), &j).await,
        WriteOutcome::NeedsHuman { .. }
    ));
    assert_eq!(j.history().last(), Some(&WriteState::Checking));
    assert_eq!(r.exec().count("gh_pr_comment"), 1);
}

async fn journal_in(
    st: WriteState,
    verify_reply: Result<Output, RunnerError>,
) -> (Runner<MockExec>, WriteOutcome) {
    let r = runner();
    r.exec().ok("gh_pr_view", VIEW_1).ok("gh_pr_comment", "");
    r.exec().script("gh_pr_last_comment", verify_reply);
    let j = Journal::default();
    let op = comment_op();
    j.record(&op.name, &op.key(), &st);
    let out = r.write(op, &j).await;
    (r, out)
}

#[tokio::test]
async fn journal_checking_or_writing_never_reexecutes() {
    for st in [
        WriteState::Checking,
        WriteState::Writing,
        WriteState::Unknown,
    ] {
        // verify confirms → Verified, zero write execs
        let ok = Ok(Output {
            code: 0,
            stdout: last("LGTM, ready for review."),
            stderr: String::new(),
        });
        let (r, out) = journal_in(st.clone(), ok).await;
        assert_eq!(out, WriteOutcome::Verified, "{st:?}");
        assert_eq!(r.exec().count("gh_pr_comment"), 0);
        assert_eq!(
            r.exec().count("gh_pr_view"),
            0,
            "no precondition read either"
        );
        assert_eq!(r.exec().count("gh_pr_last_comment"), 1);
        // inconclusive → NeedsHuman
        let (r, out) = journal_in(st.clone(), Err(RunnerError::Timeout)).await;
        assert!(matches!(out, WriteOutcome::NeedsHuman { .. }), "{st:?}");
        assert_eq!(r.exec().count("gh_pr_comment"), 0);
        // verify says absent → still NeedsHuman (unsure write never retried)
        let absent = Ok(Output {
            code: 0,
            stdout: last("other"),
            stderr: String::new(),
        });
        let (r, out) = journal_in(st.clone(), absent).await;
        assert!(matches!(out, WriteOutcome::NeedsHuman { .. }), "{st:?}");
        assert_eq!(r.exec().count("gh_pr_comment"), 0);
    }
}

#[tokio::test]
async fn inconsistent_or_unpermitted_ops_fail_closed() {
    let r = runner();
    r.exec()
        .ok("gh_pr_view", VIEW_1)
        .ok("gh_pr_comment", "")
        .ok("gh_pr_auto_merge", "");
    let j = Journal::default();
    let mut op = comment_op();
    op.verify = Verify::GhPrLastCommentMatches {
        sha256: body_sha256("different"),
    };
    assert!(matches!(r.write(op, &j).await, WriteOutcome::Failed { .. }));
    let mut op = am_op();
    op.verify = Verify::GhPrLastCommentMatches { sha256: "x".into() };
    assert!(matches!(r.write(op, &j).await, WriteOutcome::Failed { .. }));
    let mut op = am_op();
    op.shape = Shape::GhPrView {
        repo: repo(),
        number: 5,
    };
    assert!(matches!(r.write(op, &j).await, WriteOutcome::Failed { .. }));
    let ro = Runner::new(
        MockExec::new(),
        RunnerPolicy::default(),
        Redactor::default(),
    );
    ro.exec().ok("gh_pr_view", VIEW_1);
    assert!(matches!(
        ro.write(am_op(), &j).await,
        WriteOutcome::Failed { .. }
    ));
    assert!(ro.exec().calls().is_empty());
    assert_eq!(
        r.exec().count("gh_pr_comment") + r.exec().count("gh_pr_auto_merge"),
        0
    );
}

/// One auto-merge try against a PR state; returns the outcome and the write count.
async fn am_try(decision: &str, checks: &str, without_review: bool) -> (WriteOutcome, usize) {
    let r = runner();
    let view = serde_json::json!({"headRefOid": "abc", "comments": [],
        "autoMergeRequest": null, "reviewDecision": decision})
    .to_string();
    r.exec()
        .ok("gh_pr_view", &view)
        .ok("gh_pr_view", VIEW_AM)
        .ok("gh_pr_checks", checks)
        .ok("gh_pr_auto_merge", "");
    let mut op = am_op();
    op.expect = Precondition::ApprovedAndGreen { without_review };
    let out = r.write(op, &Journal::default()).await;
    (out, r.exec().count("gh_pr_auto_merge"))
}

#[tokio::test]
async fn auto_merge_refused_when_not_approved() {
    for decision in ["REVIEW_REQUIRED", "CHANGES_REQUESTED", ""] {
        let (out, n) = am_try(decision, PASS, false).await;
        assert!(
            matches!(&out, WriteOutcome::Failed { reason } if reason.contains("approving review")),
            "{decision:?}: {out:?}"
        );
        assert_eq!(n, 0, "{decision:?}: no write");
    }
    assert_eq!(
        am_try("APPROVED", PASS, false).await,
        (WriteOutcome::Verified, 1)
    );
    // The per-repo opt-out skips the approval test only.
    assert_eq!(
        am_try("REVIEW_REQUIRED", PASS, true).await,
        (WriteOutcome::Verified, 1)
    );
}

#[tokio::test]
async fn auto_merge_refused_when_checks_red() {
    for checks in [
        r#"[{"name":"ci","bucket":"fail"}]"#,
        r#"[{"name":"ci","bucket":"pass"},{"name":"b","bucket":"cancel"}]"#,
        r#"[{"name":"ci","bucket":"pass"},{"name":"b","bucket":"pending"}]"#,
        r#"[{"name":"ci"}]"#,
        "[]",
        "",
        "not json",
    ] {
        for without_review in [false, true] {
            let (out, n) = am_try("APPROVED", checks, without_review).await;
            assert!(
                matches!(out, WriteOutcome::Failed { .. }),
                "{checks:?}: {out:?}"
            );
            assert_eq!(n, 0, "{checks:?}: no write");
        }
    }
    // A failed checks read also fails closed.
    let r = runner();
    r.exec().ok("gh_pr_view", VIEW_1);
    r.exec().script("gh_pr_checks", Err(RunnerError::Timeout));
    assert!(matches!(
        r.write(am_op(), &Journal::default()).await,
        WriteOutcome::Failed { .. }
    ));
    assert_eq!(r.exec().count("gh_pr_auto_merge"), 0);
}

/// An auto-merge write with any other precondition is refused before anything runs, so no
/// caller can skip the approved-and-green gate.
#[tokio::test]
async fn auto_merge_without_gate_precondition_is_refused() {
    for expect in [
        Precondition::HeadSha("abc".into()),
        Precondition::CommentCount(1),
    ] {
        let r = runner();
        r.exec()
            .ok("gh_pr_view", VIEW_1)
            .ok("gh_pr_checks", PASS)
            .ok("gh_pr_auto_merge", "");
        let mut op = am_op();
        op.expect = expect;
        assert!(matches!(
            r.write(op, &Journal::default()).await,
            WriteOutcome::Failed { .. }
        ));
        assert!(r.exec().calls().is_empty());
    }
}

fn by_me_op() -> WriteOp {
    let mut op = comment_op();
    op.expect = Precondition::NoCommentByMe {
        login: "me".into(),
        sha256: body_sha256(BODY),
    };
    op
}

#[tokio::test]
async fn duplicate_comment_never_posted() {
    // Long PR: my identical comment sits among 300 others (written from another machine).
    let mut cs: Vec<_> = (0..300)
        .map(|i| serde_json::json!({"body": format!("c{i}"), "author": {"login": "bob"}}))
        .collect();
    cs.insert(
        7,
        serde_json::json!({"body": "LGTM, ready for review.", "author": {"login": "Me"}}),
    );
    let view = serde_json::json!({"headRefOid":"abc","comments":cs}).to_string();
    let r = runner();
    r.exec().ok("gh_pr_view", &view);
    let j = Journal::default();
    assert_eq!(r.write(by_me_op(), &j).await, WriteOutcome::Verified);
    assert_eq!(r.exec().count("gh_pr_comment"), 0);
    assert_eq!(j.history(), vec![WriteState::Verified]);
}

#[tokio::test]
async fn comment_by_other_or_other_body_is_posted() {
    // Same body by someone else, and my different body: neither blocks the write.
    let view = serde_json::json!({"headRefOid":"abc","comments":[
        {"body": "LGTM, ready for review.", "author": {"login": "bob"}},
        {"body": "other", "author": {"login": "me"}}]})
    .to_string();
    let r = runner();
    r.exec()
        .ok("gh_pr_view", &view)
        .ok("gh_pr_comment", "")
        .ok("gh_pr_last_comment", &last("LGTM, ready for review."));
    assert_eq!(
        r.write(by_me_op(), &Journal::default()).await,
        WriteOutcome::Verified
    );
    assert_eq!(r.exec().count("gh_pr_comment"), 1);
}

// ---- copilot review request (CAS on head) ----
const CHEAD: &str = "0123456789abcdef0123456789abcdef01234567";
fn cop_runner() -> Runner<MockExec> {
    Runner::new(
        MockExec::new(),
        RunnerPolicy::with_writes(&["gh_copilot_review_request"]).unwrap(),
        Redactor::default(),
    )
}
fn cop_op() -> WriteOp {
    WriteOp {
        name: "copilot".into(),
        shape: Shape::GhCopilotReviewRequest {
            repo: repo(),
            number: 5,
        },
        verify: Verify::CopilotRequested {
            bots: vec!["review-bot".into()],
            head: CHEAD.into(),
        },
        expect: Precondition::HeadSha(CHEAD.into()),
    }
}
const PENDING_BOT: &str = r#"{"data":{"repository":{"pullRequest":{"reviewRequests":{"nodes":[{"requestedReviewer":{"__typename":"Bot","login":"review-bot"}}]},"reviews":{"nodes":[]}}}}}"#;
const NO_BOT: &str = r#"{"data":{"repository":{"pullRequest":{"reviewRequests":{"nodes":[]},"reviews":{"nodes":[]}}}}}"#;

#[tokio::test]
async fn copilot_head_mismatch_refuses_without_writing() {
    let r = cop_runner();
    r.exec()
        .ok(
            "gh_pr_view",
            r#"{"headRefOid":"fedcba9876543210fedcba9876543210fedcba98"}"#,
        )
        .ok("gh_copilot_review_request", "");
    let j = Journal::default();
    assert!(matches!(
        r.write(cop_op(), &j).await,
        WriteOutcome::Failed { .. }
    ));
    assert_eq!(r.exec().count("gh_copilot_review_request"), 0);
}

#[tokio::test]
async fn copilot_verified_path_and_idempotence() {
    let r = cop_runner();
    r.exec()
        .ok("gh_pr_view", &format!(r#"{{"headRefOid":"{CHEAD}"}}"#))
        .ok("gh_copilot_review_request", "")
        .ok("gh_pr_review_rounds", PENDING_BOT);
    let j = Journal::default();
    assert_eq!(r.write(cop_op(), &j).await, WriteOutcome::Verified);
    assert_eq!(
        j.history(),
        vec![
            WriteState::Writing,
            WriteState::Checking,
            WriteState::Verified
        ]
    );
    assert_eq!(r.write(cop_op(), &j).await, WriteOutcome::Verified);
    assert_eq!(r.exec().count("gh_copilot_review_request"), 1);
}

#[tokio::test]
async fn copilot_unsure_journal_never_reruns() {
    for st in [
        WriteState::Writing,
        WriteState::Checking,
        WriteState::Unknown,
    ] {
        for (fx, verified) in [(PENDING_BOT, true), (NO_BOT, false)] {
            let r = cop_runner();
            r.exec()
                .ok("gh_pr_view", &format!(r#"{{"headRefOid":"{CHEAD}"}}"#))
                .ok("gh_copilot_review_request", "")
                .ok("gh_pr_review_rounds", fx);
            let j = Journal::default();
            let op = cop_op();
            j.record(&op.name, &op.key(), &st);
            let out = r.write(op, &j).await;
            assert_eq!(r.exec().count("gh_copilot_review_request"), 0);
            if verified {
                assert_eq!(out, WriteOutcome::Verified);
            } else {
                assert!(matches!(out, WriteOutcome::NeedsHuman { .. }));
            }
        }
    }
}

#[tokio::test]
async fn copilot_op_must_pin_the_verified_head() {
    let r = cop_runner();
    let mut op = cop_op();
    op.expect = Precondition::HeadSha("fedcba9876543210fedcba9876543210fedcba98".into());
    assert!(matches!(
        r.write(op, &Journal::default()).await,
        WriteOutcome::Failed { .. }
    ));
    let mut op = cop_op();
    op.expect = Precondition::CommentCount(0);
    assert!(matches!(
        r.write(op, &Journal::default()).await,
        WriteOutcome::Failed { .. }
    ));
    assert_eq!(r.exec().count("gh_copilot_review_request"), 0);
}
