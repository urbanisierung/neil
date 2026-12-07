//! PR watch: labelled PRs -> `watch_prs` with ready / mine / reasons; approve gates.
use neil_core::{PrRef, config::load_str};
use neil_github::pr_watch::{self, ApproveResult, ApproveTarget, Watch};
use neil_github::{GhAction, permits_repo};
use neil_runner::{MockExec, Redactor, Runner, RunnerPolicy, WriteJournal, WriteState};
use neil_storage::Db;
use std::{collections::HashMap, sync::Mutex};

const H: &str = "0123456789abcdef0123456789abcdef01234567";
const TOKEN: &str = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";

fn cfg(approve: bool) -> neil_core::config::Config {
    load_str(&format!(
        r#"[[environments]]
id="default"
cloud_env_id="e"
[[repos]]
slug="acme/api"
policy="keelstack"
[repos.review_flow]
approve = {approve}
[[source]]
id="watch"
kind="pr_watch"
repos=["acme/api"]
label="ready"
every_secs=120
"#
    ))
    .unwrap()
}

fn pr(n: u64, author: &str, extra: &str) -> String {
    format!(
        r#"{{"number":{n},"title":"PR {n}","url":"https://github.com/acme/api/pull/{n}","author":{{"login":"{author}"}},"assignees":[],"isDraft":false,"headRefOid":"{H}","updatedAt":"2026-01-02T03:04:05Z","mergeable":"MERGEABLE","mergeStateStatus":"BLOCKED","reviewDecision":"REVIEW_REQUIRED","state":"OPEN"{extra}}}"#
    )
}
const THREADS: &str = r#"{"data":{"repository":{"pullRequest":{"reviewThreads":{"nodes":[]}}}}}"#;

#[test]
fn watches_come_from_enabled_sources_only() {
    let c = cfg(true);
    let w = pr_watch::watches(&c);
    assert_eq!(w.len(), 1);
    assert_eq!(w[0].label.as_str(), "ready");
    assert_eq!(w[0].every_secs, 120);
    let mut s = c.source[0].clone();
    s.enabled = false;
    assert!(Watch::of(&s).is_none());
    let mut s = c.source[0].clone();
    s.label = "--repo=x".into();
    assert!(Watch::of(&s).is_none());
}

#[tokio::test]
async fn poll_stores_ready_mine_and_reasons() {
    let db = Db::open_in_memory().unwrap();
    let m = MockExec::new();
    let list = format!(
        "[{},{},{},{}]",
        pr(1, "alice", ""),
        pr(2, "me", ""),
        pr(3, "bob", r#","assignees":[{"login":"ME"}]"#).replace(r#""assignees":[],"#, ""),
        pr(4, "carol", &format!(r#","title2":"x""#))
            .replace(r#""mergeable":"MERGEABLE""#, r#""mergeable":"CONFLICTING""#)
            .replace("PR 4", &format!("PR {TOKEN}")),
    );
    m.ok("gh_pr_list_labeled", &list)
        .ok(
            "gh_pr_checks_required",
            r#"[{"name":"ci","bucket":"pass"}]"#,
        )
        .ok("gh_pr_threads", THREADS);
    let r = Runner::new(m, RunnerPolicy::read_only(), Redactor::default());
    let w = &pr_watch::watches(&cfg(true))[0];
    let o = pr_watch::poll(&db, &r, &Redactor::default(), w, "me", 1000).await;
    assert_eq!(o, neil_github::ext_prs::Outcome::Updated);
    let rows = db.list_watch_prs().unwrap();
    assert_eq!(rows.len(), 4);
    let get = |n| rows.iter().find(|x| x.number == n).unwrap();
    assert!(get(1).ready && !get(1).mine);
    assert!(get(2).mine, "author is me");
    assert!(get(3).mine, "assignee is me (case-insensitive)");
    assert!(!get(4).ready);
    assert_eq!(get(4).reasons, "merge conflicts");
    assert!(!get(4).title.contains(TOKEN), "title redacted");
    // Conflicting PR: no checks/threads read for it.
    assert_eq!(r.exec().count("gh_pr_checks_required"), 3);
    // Approve all = ready and not mine only.
    let a: Vec<u64> = pr_watch::approvable(&rows)
        .iter()
        .map(|r| r.number)
        .collect();
    assert_eq!(a, vec![1]);
    // Nothing written by a poll.
    assert!(
        r.exec()
            .calls()
            .iter()
            .all(|c| c.shape() != "gh_pr_approve")
    );
}

#[tokio::test]
async fn closed_or_unlabelled_prs_are_pruned() {
    let db = Db::open_in_memory().unwrap();
    let m = MockExec::new();
    m.ok("gh_pr_list_labeled", &format!("[{}]", pr(1, "alice", "")))
        .ok("gh_pr_checks_required", "")
        .ok("gh_pr_threads", THREADS);
    let r = Runner::new(m, RunnerPolicy::read_only(), Redactor::default());
    let w = &pr_watch::watches(&cfg(true))[0];
    pr_watch::poll(&db, &r, &Redactor::default(), w, "me", 1000).await;
    assert_eq!(db.list_watch_prs().unwrap().len(), 1);
    let m = MockExec::new();
    m.ok("gh_pr_list_labeled", "[]");
    let r = Runner::new(m, RunnerPolicy::read_only(), Redactor::default());
    pr_watch::poll(&db, &r, &Redactor::default(), w, "me", 2000).await;
    assert!(db.list_watch_prs().unwrap().is_empty());
}

#[derive(Default)]
struct J(Mutex<HashMap<(String, String), WriteState>>);
impl WriteJournal for J {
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

fn target(n: u64) -> ApproveTarget {
    ApproveTarget {
        pr: PrRef {
            repo: "acme/api".parse().unwrap(),
            number: n,
        },
        head: H.into(),
        title: format!("PR {n}"),
    }
}

#[test]
fn approve_needs_the_repo_flag() {
    assert!(permits_repo(&cfg(true).repos[0], GhAction::Approve));
    assert!(!permits_repo(&cfg(false).repos[0], GhAction::Approve));
}

#[tokio::test]
async fn approve_gates_refuse_before_any_command() {
    let r = Runner::new(
        MockExec::new(),
        RunnerPolicy::with_writes(&["gh_pr_approve"]).unwrap(),
        Redactor::default(),
    );
    let j = J::default();
    let off = cfg(false).repos;
    assert!(matches!(
        pr_watch::approve(&r, &j, &off, &target(1), "me").await,
        ApproveResult::Skipped(_)
    ));
    assert!(matches!(
        pr_watch::approve(&r, &j, &[], &target(1), "me").await,
        ApproveResult::Skipped(_)
    ));
    let on = cfg(true).repos;
    assert!(matches!(
        pr_watch::approve(&r, &j, &on, &target(1), "").await,
        ApproveResult::Skipped(_)
    ));
    assert!(r.exec().calls().is_empty());
}

#[tokio::test]
async fn approve_many_skips_a_moved_head_and_approves_the_rest() {
    let m = MockExec::new();
    let view = |n: u64, head: &str| {
        format!(
            r#"{{"number":{n},"state":"OPEN","isDraft":false,"mergeable":"MERGEABLE","mergeStateStatus":"BLOCKED","reviewDecision":"","headRefOid":"{head}","author":{{"login":"alice"}},"assignees":[]}}"#
        )
    };
    // PR 1: head moved. PR 2: unchanged and ready.
    m.ok("gh_pr_view", &view(1, &"f".repeat(40)))
        .ok("gh_pr_view", &view(2, H))
        .ok("gh_pr_checks_required", "")
        .ok("gh_pr_threads", THREADS)
        .ok("gh_pr_approve", "{}")
        .ok(
            "gh_pr_reviews",
            &format!(
                r#"{{"latestReviews":[{{"author":{{"login":"me"}},"state":"APPROVED","commit":{{"oid":"{H}"}}}}]}}"#
            ),
        );
    let r = Runner::new(
        m,
        RunnerPolicy::with_writes(&["gh_pr_approve"]).unwrap(),
        Redactor::default(),
    );
    let out = pr_watch::approve_many(
        &r,
        &J::default(),
        &cfg(true).repos,
        &[target(1), target(2)],
        "me",
    )
    .await;
    assert!(matches!(&out[0].1, ApproveResult::Skipped(w) if w.contains("head changed")));
    assert_eq!(out[1].1, ApproveResult::Approved);
    assert_eq!(r.exec().count("gh_pr_approve"), 1);
    // The write argv names PR 2 only; no label, comment or branch shape ran.
    let shapes: Vec<_> = r.exec().calls().iter().map(|c| c.shape()).collect();
    for s in [
        "gh_pr_comment",
        "gh_pr_review_request",
        "gh_pr_auto_merge",
        "gh_pr_ready",
    ] {
        assert!(!shapes.contains(&s));
    }
}
