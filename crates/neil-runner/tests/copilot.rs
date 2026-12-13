//! Copilot review request / review rounds shapes: argv, names, validation, verify parsing.
use neil_core::RepoSlug;
use neil_runner::shape::{CommitSha, bot_login_matches, deny_scan_for};
use neil_runner::*;
use std::collections::HashMap;
use std::sync::Mutex;

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
const OLD: &str = "fedcba9876543210fedcba9876543210fedcba98";

fn repo() -> RepoSlug {
    "acme/widgets".parse().unwrap()
}
fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}
fn bots() -> Vec<String> {
    vec!["review-bot".into()]
}
fn rounds(pending: &[(&str, &str)], reviews: &[(&str, &str, &str, u32)]) -> String {
    let req: Vec<_> = pending
        .iter()
        .map(|(t, l)| serde_json::json!({"requestedReviewer": {"__typename": t, "login": l}}))
        .collect();
    let rev: Vec<_> = reviews
        .iter()
        .enumerate()
        .map(|(i, (t, l, oid, n))| {
            serde_json::json!({"databaseId": 100 + i, "author": {"__typename": t, "login": l},
            "state": "COMMENTED", "submittedAt": "2026-01-02T03:04:05Z",
            "commit": {"oid": oid}, "comments": {"totalCount": n}})
        })
        .collect();
    serde_json::json!({"data": {"viewer": {"login": "octo-dev"}, "repository": {"pullRequest": {
        "state": "OPEN", "author": {"login": "octo-dev"}, "headRefOid": HEAD,
        "reviewRequests": {"nodes": req}, "reviews": {"nodes": rev}}}}})
    .to_string()
}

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

fn request() -> Shape {
    Shape::GhCopilotReviewRequest {
        repo: repo(),
        number: 9,
    }
}
fn op(bots: Vec<String>, pin: &str) -> WriteOp {
    WriteOp {
        name: "copilot".into(),
        shape: request(),
        verify: Verify::CopilotRequested {
            bots,
            head: HEAD.into(),
        },
        expect: Precondition::HeadSha(pin.into()),
    }
}
fn runner() -> Runner<MockExec> {
    Runner::new(
        MockExec::new(),
        RunnerPolicy::with_writes(&["gh_copilot_review_request"]).unwrap(),
        Redactor::default(),
    )
}

#[test]
fn request_argv_is_exact() {
    let r = request().render();
    assert_eq!(r.program(), "gh");
    assert_eq!(
        r.argv(),
        s(&[
            "api",
            "-X",
            "POST",
            "repos/acme/widgets/pulls/9/copilot-code-review"
        ])
        .as_slice()
    );
    assert!(r.stdin().is_none());
    assert!(request().is_write());
    request().validate().unwrap();
    deny_scan(&r).unwrap();
}

#[test]
fn request_scan_refuses_anything_else() {
    let base = request().render().argv().to_vec();
    for (i, v) in [
        (2, "PUT"),
        (3, "repos/acme/widgets/pulls/0/copilot-code-review"),
        (3, "repos/acme/widgets/pulls/9/reviews"),
        (3, "repos/acme/widgets/pulls/9/merge"),
    ] {
        let mut a = base.clone();
        a[i] = v.into();
        assert!(
            deny_scan_for("gh_copilot_review_request", "gh", &a).is_err(),
            "{a:?}"
        );
    }
    let mut a = base.clone();
    a.extend(s(&["--raw-field", "x=1"]));
    assert!(deny_scan_for("gh_copilot_review_request", "gh", &a).is_err());
    assert!(deny_scan_for("gh_copilot_review_request", "git", &base).is_err());
    // the method gate still holds for every other shape
    assert!(deny_scan_for("gh_api_get", "gh", &base).is_err());
}

#[test]
fn rounds_argv_and_names() {
    let sh = Shape::GhPrReviewRounds {
        repo: repo(),
        number: 9,
    };
    let r = sh.render();
    assert_eq!(r.program(), "gh");
    let a = r.argv();
    assert_eq!(&a[..3], s(&["api", "graphql", "--raw-field"]).as_slice());
    assert_eq!(
        a[3],
        "query=query{viewer{login} repository(owner:\"acme\",name:\"widgets\"){pullRequest(number:9){state author{login} headRefOid reviewRequests(first:20){nodes{requestedReviewer{__typename ... on Bot{login} ... on User{login}}}} reviews(last:50){nodes{databaseId author{__typename login} state submittedAt commit{oid} comments{totalCount}}}}}}"
    );
    assert_eq!(a.len(), 4);
    assert!(!sh.is_write());
    assert_eq!(sh.name(), "gh_pr_review_rounds");
    assert_eq!(request().name(), "gh_copilot_review_request");
    assert_eq!(sh.pr().unwrap().number, 9);
    assert!(Shape::NAMES.contains(&"gh_pr_review_rounds"));
    assert!(Shape::NAMES.contains(&"gh_copilot_review_request"));
    assert!(Shape::WRITE_NAMES.contains(&"gh_copilot_review_request"));
    assert!(!Shape::WRITE_NAMES.contains(&"gh_pr_review_rounds"));
    deny_scan(&r).unwrap();
}

#[test]
fn pull_api_path() {
    let g = Shape::GhApiGet {
        path: ApiPath::Pull(repo(), 9),
        etag: None,
    };
    assert_eq!(
        g.render().argv().last().unwrap(),
        "repos/acme/widgets/pulls/9"
    );
    g.validate().unwrap();
    assert!(!g.is_write());
}

#[test]
fn bot_login_matching() {
    let b = bots();
    assert!(bot_login_matches("review-bot", &b));
    assert!(bot_login_matches("Review-Bot[bot]", &b));
    assert!(bot_login_matches(
        "review-bot",
        &["REVIEW-BOT[bot]".to_string()]
    ));
    assert!(!bot_login_matches("octo-dev", &b));
    assert!(!bot_login_matches("review-bot", &[]));
    assert!(!bot_login_matches("", &["".to_string()]));
}

#[tokio::test]
async fn verify_pending_bot_request() {
    let r = runner();
    r.exec()
        .ok("gh_pr_view", &format!(r#"{{"headRefOid":"{HEAD}"}}"#))
        .ok("gh_copilot_review_request", "")
        .ok(
            "gh_pr_review_rounds",
            &rounds(&[("Bot", "review-bot")], &[]),
        );
    let j = Journal::default();
    assert_eq!(r.write(op(bots(), HEAD), &j).await, WriteOutcome::Verified);
    assert_eq!(r.exec().count("gh_copilot_review_request"), 1);
    assert_eq!(
        op(bots(), HEAD).key(),
        format!("acme/widgets#9:copilot:{HEAD}")
    );
}

#[tokio::test]
async fn verify_zero_comment_bot_review_on_head() {
    let r = runner();
    r.exec()
        .ok("gh_pr_view", &format!(r#"{{"headRefOid":"{HEAD}"}}"#))
        .ok("gh_copilot_review_request", "")
        .ok(
            "gh_pr_review_rounds",
            &rounds(&[], &[("Bot", "review-bot", HEAD, 0)]),
        );
    assert_eq!(
        r.write(op(bots(), HEAD), &Journal::default()).await,
        WriteOutcome::Verified
    );
}

#[tokio::test]
async fn user_named_like_the_bot_is_not_a_bot() {
    let r = runner();
    r.exec()
        .ok("gh_pr_view", &format!(r#"{{"headRefOid":"{HEAD}"}}"#))
        .ok("gh_copilot_review_request", "")
        .ok(
            "gh_pr_review_rounds",
            &rounds(
                &[("User", "review-bot")],
                &[("User", "review-bot", HEAD, 2)],
            ),
        );
    let j = Journal::default();
    assert!(matches!(
        r.write(op(bots(), HEAD), &j).await,
        WriteOutcome::Failed { .. }
    ));
    assert_eq!(
        j.last("copilot", &op(bots(), HEAD).key()),
        Some(WriteState::Unknown)
    );
}

#[tokio::test]
async fn bot_review_of_old_head_or_other_bot_does_not_verify() {
    for fx in [
        rounds(&[], &[("Bot", "review-bot", OLD, 1)]),
        rounds(&[("Bot", "other-bot")], &[]),
    ] {
        let r = runner();
        r.exec()
            .ok("gh_pr_view", &format!(r#"{{"headRefOid":"{HEAD}"}}"#))
            .ok("gh_copilot_review_request", "")
            .ok("gh_pr_review_rounds", &fx);
        assert!(matches!(
            r.write(op(bots(), HEAD), &Journal::default()).await,
            WriteOutcome::Failed { .. }
        ));
    }
    // empty bot list: any Bot counts
    let r = runner();
    r.exec()
        .ok("gh_pr_view", &format!(r#"{{"headRefOid":"{HEAD}"}}"#))
        .ok("gh_copilot_review_request", "")
        .ok("gh_pr_review_rounds", &rounds(&[("Bot", "other-bot")], &[]));
    assert_eq!(
        r.write(op(vec![], HEAD), &Journal::default()).await,
        WriteOutcome::Verified
    );
}

#[test]
fn rounds_json_is_valid_for_sha_type() {
    CommitSha::new(HEAD).unwrap();
    assert_eq!(
        Shape::GhPrReviewRounds {
            repo: repo(),
            number: 1
        }
        .render()
        .argv()
        .len(),
        4
    );
}
