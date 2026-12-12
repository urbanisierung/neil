use neil_core::{
    PrRef,
    config::{ReviewFlow, load_str},
};
use neil_github::*;
use neil_runner::*;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

#[derive(Default)]
struct Journal(Mutex<HashMap<(String, String), WriteState>>);
impl WriteJournal for Journal {
    fn record(&self, op: &str, key: &str, st: &WriteState) {
        self.0
            .lock()
            .unwrap()
            .insert((op.into(), key.into()), st.clone());
    }
    fn last(&self, op: &str, key: &str) -> Option<WriteState> {
        self.0
            .lock()
            .unwrap()
            .get(&(op.into(), key.into()))
            .cloned()
    }
}

fn flow(steps: &[&str], auto: bool) -> ReviewFlow {
    ReviewFlow {
        steps: steps.iter().map(|s| s.to_string()).collect(),
        reviewers: vec!["octo".into()],
        auto_merge: auto,
        auto_merge_without_review: false,
        approve: false,
    }
}
fn snap() -> PrSnapshot {
    let mut s = parse_pr_view(include_str!("fixtures/pr_view.json")).unwrap();
    s.review_requested = false;
    s
}
const ALL: &[&str] = &[
    "self_review",
    "request_review",
    "address_comments",
    "enable_auto_merge",
];

#[test]
fn next_step_sequence() {
    use ReviewStep::*;
    let f = flow(ALL, true);
    let mut s = snap();
    assert_eq!(next_step(&f, &s, &[]), Some(SelfReview));
    assert_eq!(next_step(&f, &s, &[SelfReview]), Some(RequestReview));
    s.review_requested = true;
    assert_eq!(
        next_step(&f, &s, &[SelfReview]),
        Some(EnableAutoMerge),
        "address_comments skipped w/o changes requested"
    );
    s.review_decision = Some("CHANGES_REQUESTED".into());
    assert_eq!(next_step(&f, &s, &[SelfReview]), Some(AddressComments));
    assert_eq!(
        next_step(&f, &s, &[SelfReview, AddressComments]),
        Some(EnableAutoMerge)
    );
    s.auto_merge = true;
    assert_eq!(next_step(&f, &s, &[SelfReview, AddressComments]), None);
    s.auto_merge = false;
    assert_eq!(
        next_step(&flow(ALL, false), &s, &[SelfReview, AddressComments]),
        None
    );
    s.state = "MERGED".into();
    assert_eq!(next_step(&f, &s, &[]), None);
    assert_eq!(next_step(&flow(&["bogus"], true), &snap(), &[]), None);
}

const CFG: &str = r#"
[[environments]]
id = "default"
cloud_env_id = "e"
[[repos]]
slug = "acme/api"
policy = "keelstack"
[repos.review_flow]
steps = ["self_review", "request_review", "enable_auto_merge"]
reviewers = ["octo"]
auto_merge = true
"#;

fn view(am: bool, rr: bool) -> String {
    let mut v: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/pr_view.json")).unwrap();
    v["autoMergeRequest"] = if am {
        serde_json::json!({"mergeMethod":"SQUASH"})
    } else {
        serde_json::Value::Null
    };
    if !rr {
        v["reviewRequests"] = serde_json::json!([]);
    }
    v.to_string()
}

const PASS: &str = r#"[{"name":"ci","state":"SUCCESS","bucket":"pass"}]"#;

/// `view` with the review decision and approval set.
fn view_dec(am: bool, rr: bool, decision: &str) -> String {
    let mut v: serde_json::Value = serde_json::from_str(&view(am, rr)).unwrap();
    v["reviewDecision"] = decision.into();
    v.to_string()
}

fn client() -> GhClient<MockExec> {
    let pol = RunnerPolicy::with_writes(&["gh_pr_auto_merge", "gh_pr_review_request"]).unwrap();
    GhClient::new(Arc::new(Runner::new(
        MockExec::new(),
        pol,
        Redactor::default(),
    )))
}

#[tokio::test]
async fn advance_full_flow_auto_merge_once() {
    let cfg = load_str(CFG).unwrap();
    let repo = &cfg.repos[0];
    let pr = PrRef {
        repo: repo.slug.clone(),
        number: 42,
    };
    let c = client();
    let m = c.runner().exec();
    m.ok("gh_pr_checks", PASS)
        .ok("gh_pr_review_request", "")
        .ok("gh_pr_auto_merge", "");
    let j = Journal::default();

    // 1. self review → event, then waiting until session completes it.
    m.ok("gh_pr_view", &view(false, false));
    let a = advance(&c, repo, &pr, &j).await.unwrap();
    assert!(
        matches!(a, Advance::Event { step: ReviewStep::SelfReview, ref kind, .. } if kind == "review.self_review")
    );
    assert_eq!(
        advance(&c, repo, &pr, &j).await.unwrap(),
        Advance::Waiting {
            step: ReviewStep::SelfReview
        }
    );
    review_flow::complete_step(&j, &pr, ReviewStep::SelfReview);

    // 2. request review via compiled shape. The unapproved view above is the snapshot here;
    // queue the approved views for step 3 (snapshot, precondition, verify) behind it.
    // snapshot, gate (shown), gate (write precondition), verify
    m.ok("gh_pr_view", &view_dec(false, true, "APPROVED"))
        .ok("gh_pr_view", &view_dec(false, true, "APPROVED"))
        .ok("gh_pr_view", &view_dec(false, true, "APPROVED"))
        .ok("gh_pr_view", &view_dec(true, true, "APPROVED"));
    let a = advance(&c, repo, &pr, &j).await.unwrap();
    assert_eq!(
        a,
        Advance::Wrote {
            step: ReviewStep::RequestReview,
            outcome: WriteOutcome::Verified
        }
    );
    assert_eq!(m.count("gh_pr_review_request"), 1);

    // 3. auto-merge: queue is [sticky-so-far(off) → snapshot, off → precondition, on → verify, sticky].
    let a = advance(&c, repo, &pr, &j).await.unwrap();
    assert_eq!(
        a,
        Advance::Wrote {
            step: ReviewStep::EnableAutoMerge,
            outcome: WriteOutcome::Verified
        }
    );
    assert_eq!(advance(&c, repo, &pr, &j).await.unwrap(), Advance::Done);
    assert_eq!(advance(&c, repo, &pr, &j).await.unwrap(), Advance::Done);

    assert_eq!(m.count("gh_pr_auto_merge"), 1, "auto-merge exactly once");
    for call in m.calls() {
        deny_scan(&call).unwrap();
        if call.argv().iter().any(|a| a == "merge") {
            assert_eq!(call.shape(), "gh_pr_auto_merge");
            assert!(call.argv().iter().any(|a| a == "--auto"));
            // Bound to the head commit from the snapshot Neil decided on.
            let a = call.argv();
            let i = a.iter().position(|x| x == "--match-head-commit").unwrap();
            assert_eq!(a[i + 1], FIXTURE_HEAD);
        }
    }
}

const FIXTURE_HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

#[tokio::test]
async fn advance_auto_merge_without_valid_head_is_denied() {
    let cfg = load_str(CFG).unwrap();
    let repo = &cfg.repos[0];
    let pr = PrRef {
        repo: repo.slug.clone(),
        number: 42,
    };
    for head in [
        serde_json::Value::Null,
        "".into(),
        "abc".into(),
        "ZZ".repeat(20).into(),
    ] {
        let c = client();
        let m = c.runner().exec();
        let j = Journal::default();
        review_flow::complete_step(&j, &pr, ReviewStep::SelfReview);
        let mut v: serde_json::Value =
            serde_json::from_str(&view_dec(false, true, "APPROVED")).unwrap();
        v["headRefOid"] = head.clone();
        m.ok("gh_pr_checks", PASS).ok("gh_pr_view", &v.to_string());
        let a = advance(&c, repo, &pr, &j).await.unwrap();
        assert!(
            matches!(
                a,
                Advance::Denied {
                    step: ReviewStep::EnableAutoMerge,
                    ..
                }
            ),
            "{head:?}: {a:?}"
        );
        assert_eq!(m.count("gh_pr_auto_merge"), 0, "{head:?}");
    }
}

#[tokio::test]
async fn advance_auto_merge_unsure_never_retried() {
    let cfg = load_str(CFG).unwrap();
    let repo = &cfg.repos[0];
    let pr = PrRef {
        repo: repo.slug.clone(),
        number: 42,
    };
    let c = client();
    let m = c.runner().exec();
    let j = Journal::default();
    review_flow::complete_step(&j, &pr, ReviewStep::SelfReview);
    let ap = view_dec(false, true, "APPROVED");
    m.ok("gh_pr_checks", PASS)
        .ok("gh_pr_view", &ap)
        .ok("gh_pr_view", &ap)
        .ok("gh_pr_view", &ap);
    m.script("gh_pr_view", Err(RunnerError::Timeout))
        .ok("gh_pr_view", &ap);
    m.script("gh_pr_auto_merge", Err(RunnerError::Timeout));
    let a = advance(&c, repo, &pr, &j).await.unwrap();
    assert!(
        matches!(
            a,
            Advance::NeedsHuman {
                step: ReviewStep::EnableAutoMerge,
                ..
            }
        ),
        "{a:?}"
    );
    // Next advances: verify-only (still off ⇒ NeedsHuman), then Unknown ⇒ NeedsHuman; never a 2nd write.
    for _ in 0..3 {
        let a = advance(&c, repo, &pr, &j).await.unwrap();
        assert!(matches!(a, Advance::NeedsHuman { .. }), "{a:?}");
    }
    assert_eq!(m.count("gh_pr_auto_merge"), 1);
}

#[tokio::test]
async fn advance_denied_by_policy() {
    let cfg = load_str(&CFG.replace("keelstack", "none")).unwrap();
    let repo = &cfg.repos[0];
    let pr = PrRef {
        repo: repo.slug.clone(),
        number: 42,
    };
    let c = client();
    c.runner()
        .exec()
        .ok("gh_pr_checks", "[]")
        .ok("gh_pr_view", &view(false, false));
    let j = Journal::default();
    review_flow::complete_step(&j, &pr, ReviewStep::SelfReview);
    let a = advance(&c, repo, &pr, &j).await.unwrap();
    assert!(
        matches!(
            a,
            Advance::Denied {
                step: ReviewStep::RequestReview,
                ..
            }
        ),
        "{a:?}"
    );
    let other = PrRef {
        repo: "evil/repo".parse().unwrap(),
        number: 1,
    };
    assert!(advance(&c, repo, &other, &j).await.is_err());
    assert!(
        c.runner()
            .exec()
            .calls()
            .iter()
            .all(|r| !Shape::WRITE_NAMES.contains(&r.shape()))
    );
}

#[tokio::test]
async fn find_pr_and_snapshot() {
    let c = client();
    c.runner()
        .exec()
        .ok("gh_pr_list", include_str!("fixtures/pr_list.json"));
    c.runner()
        .exec()
        .ok("gh_pr_view", include_str!("fixtures/pr_view.json"));
    c.runner().exec().script(
        "gh_pr_checks",
        Ok(Output {
            code: 1,
            stdout: include_str!("fixtures/pr_checks.json").into(),
            stderr: String::new(),
        }),
    );
    let repo = "acme/api".parse().unwrap();
    assert_eq!(
        c.find_pr(&repo, &BranchName::new("feat/x").unwrap())
            .await
            .unwrap(),
        Some(42)
    );
    let s = c.snapshot(&PrRef { repo, number: 42 }).await.unwrap();
    assert_eq!(s.checks, "failure");
}

#[tokio::test]
async fn checks_exit1_without_json_is_error_unless_no_checks() {
    let pr = PrRef {
        repo: "acme/api".parse().unwrap(),
        number: 42,
    };
    for (stderr, ok) in [
        ("no checks reported on the 'x' branch", true),
        ("HTTP 401: Bad credentials", false),
    ] {
        let c = client();
        c.runner()
            .exec()
            .ok("gh_pr_view", include_str!("fixtures/pr_view.json"));
        c.runner().exec().script(
            "gh_pr_checks",
            Ok(Output {
                code: 1,
                stdout: String::new(),
                stderr: stderr.into(),
            }),
        );
        assert_eq!(c.snapshot(&pr).await.is_ok(), ok, "{stderr}");
    }
}

#[tokio::test]
async fn find_session_pr_searches_by_cloud_session_id() {
    let c = client();
    c.runner().exec().ok(
        "gh_pr_search",
        include_str!("fixtures/pr_search_session.json"),
    );
    let repo = "acme/api".parse().unwrap();
    let s = neil_runner::CloudSessionRef::new("session_013rdtRmtj82hdAobEo7kNqu").unwrap();
    assert_eq!(c.find_session_pr(&repo, &s).await.unwrap(), Some(51));
    let call = c.runner().exec().calls().pop().unwrap();
    assert_eq!(
        call.argv(),
        [
            "pr",
            "list",
            "-R",
            "acme/api",
            "--state",
            "all",
            "--search",
            "session_013rdtRmtj82hdAobEo7kNqu",
            "--limit",
            "5",
            "--json",
            "number,url,state"
        ]
    );
    // never a flag or a search operator
    for bad in ["--repo x", "session_abc in:title", "session_ab", "is:open"] {
        assert!(neil_runner::CloudSessionRef::new(bad).is_err(), "{bad}");
    }
}

const CHECK_FAIL: &str = r#"[{"name":"ci","bucket":"fail"}]"#;
const CHECK_PENDING: &str = r#"[{"name":"ci","bucket":"pass"},{"name":"b","bucket":"pending"}]"#;

/// Runs the auto-merge step against one PR state; returns the outcome and write count.
async fn auto_merge_try(decision: &str, checks: &str, without_review: bool) -> (Advance, usize) {
    let mut cfg = load_str(CFG).unwrap();
    cfg.repos[0]
        .review_flow
        .as_mut()
        .unwrap()
        .auto_merge_without_review = without_review;
    let repo = &cfg.repos[0];
    let pr = PrRef {
        repo: repo.slug.clone(),
        number: 42,
    };
    let c = client();
    let m = c.runner().exec();
    let j = Journal::default();
    review_flow::complete_step(&j, &pr, ReviewStep::SelfReview);
    review_flow::complete_step(&j, &pr, ReviewStep::RequestReview);
    m.ok("gh_pr_checks", checks)
        .ok("gh_pr_view", &view_dec(false, true, decision))
        .ok("gh_pr_view", &view_dec(false, true, decision))
        .ok("gh_pr_view", &view_dec(false, true, decision))
        .ok("gh_pr_view", &view_dec(true, true, decision))
        .ok("gh_pr_auto_merge", "");
    let a = advance(&c, repo, &pr, &j).await.unwrap();
    (a, m.count("gh_pr_auto_merge"))
}

fn wrote(a: &Advance) -> bool {
    matches!(
        a,
        Advance::Wrote {
            step: ReviewStep::EnableAutoMerge,
            outcome: WriteOutcome::Verified
        }
    )
}

#[tokio::test]
async fn auto_merge_requires_approval_and_green_checks() {
    let (a, n) = auto_merge_try("APPROVED", PASS, false).await;
    assert!(wrote(&a), "{a:?}");
    assert_eq!(n, 1);
    for (decision, checks, why) in [
        ("REVIEW_REQUIRED", PASS, "not approved"),
        ("CHANGES_REQUESTED", PASS, "changes requested"),
        ("", PASS, "no decision"),
        ("APPROVED", CHECK_FAIL, "failing"),
        ("APPROVED", CHECK_PENDING, "pending"),
        ("APPROVED", "[]", "no checks"),
    ] {
        let (a, n) = auto_merge_try(decision, checks, false).await;
        assert!(
            matches!(
                a,
                Advance::Denied {
                    step: ReviewStep::EnableAutoMerge,
                    ..
                }
            ),
            "{why}: {a:?}"
        );
        assert_eq!(n, 0, "{why}: no write");
    }
}

#[tokio::test]
async fn auto_merge_without_review_skips_only_approval() {
    let (a, n) = auto_merge_try("REVIEW_REQUIRED", PASS, true).await;
    assert!(wrote(&a), "{a:?}");
    assert_eq!(n, 1);
    for checks in [CHECK_FAIL, CHECK_PENDING, "[]"] {
        let (a, n) = auto_merge_try("REVIEW_REQUIRED", checks, true).await;
        assert!(matches!(a, Advance::Denied { .. }), "{checks}: {a:?}");
        assert_eq!(n, 0);
    }
}

/// Both live auto-merge paths (PR view, workflow `gh` step) and the review flow build their
/// write with `auto_merge_op`, so each carries the approved-and-green gate (SA-10).
#[test]
fn auto_merge_op_always_carries_the_gate() {
    let mut cfg = load_str(CFG).unwrap();
    let pr = PrRef {
        repo: cfg.repos[0].slug.clone(),
        number: 42,
    };
    for without_review in [false, true] {
        cfg.repos[0]
            .review_flow
            .as_mut()
            .unwrap()
            .auto_merge_without_review = without_review;
        let op = review_flow::auto_merge_op(&cfg.repos[0], &pr, FIXTURE_HEAD, "x").unwrap();
        assert_eq!(op.expect, Precondition::ApprovedAndGreen { without_review });
        assert_eq!(op.shape.name(), "gh_pr_auto_merge");
    }
    assert!(review_flow::auto_merge_op(&cfg.repos[0], &pr, "abc", "x").is_err());
    let other = PrRef {
        repo: "acme/web".parse().unwrap(),
        number: 1,
    };
    assert!(review_flow::auto_merge_op(&cfg.repos[0], &other, FIXTURE_HEAD, "x").is_err());
    let none = load_str(&CFG.replace("keelstack", "none")).unwrap();
    assert!(review_flow::auto_merge_op(&none.repos[0], &pr, FIXTURE_HEAD, "x").is_err());
    // No caller builds the shape by hand.
    for (file, src) in [
        (
            "hub/mod.rs",
            include_str!("../../../apps/neil-desktop/src/hub/mod.rs"),
        ),
        (
            "workflows.rs",
            include_str!("../../../apps/neil-desktop/src/workflows.rs"),
        ),
    ] {
        assert!(src.contains("auto_merge_op("), "{file}");
        assert!(!src.contains("GhPrAutoMerge {"), "{file}");
    }
}
