//! PR subscriptions: filters, ready vs not ready, open condition.
use neil_github::pr_subs;
use neil_runner::{MockExec, Redactor, Runner, RunnerError, RunnerPolicy};
use neil_storage::PrSubRow;

const H: &str = "0123456789abcdef0123456789abcdef01234567";

fn pr(n: u64, author: &str, draft: bool, base: &str, labels: &[&str]) -> String {
    let l: Vec<String> = labels
        .iter()
        .map(|x| format!(r#"{{"name":"{x}"}}"#))
        .collect();
    format!(
        r#"{{"number":{n},"title":"PR {n}","url":"https://github.com/acme/widgets/pull/{n}","author":{{"login":"{author}"}},"assignees":[],"isDraft":{draft},"headRefOid":"{H}","updatedAt":"2026-01-02T03:04:05Z","mergeable":"MERGEABLE","mergeStateStatus":"CLEAN","reviewDecision":"APPROVED","state":"OPEN","baseRefName":"{base}","labels":[{}]}}"#,
        l.join(",")
    )
}
const THREADS: &str = r#"{"data":{"repository":{"pullRequest":{"reviewThreads":{"nodes":[]}}}}}"#;

fn sub() -> PrSubRow {
    PrSubRow {
        repo: "acme/widgets".into(),
        ..Default::default()
    }
}

fn runner(list: &str, checks: &str) -> Runner<MockExec> {
    let m = MockExec::new();
    m.ok("gh_pr_list_open", list)
        .ok("gh_pr_checks_required", checks)
        .ok("gh_pr_threads", THREADS);
    Runner::new(m, RunnerPolicy::read_only(), Redactor::default())
}

#[test]
fn filters() {
    let v = |s: String| serde_json::from_str::<serde_json::Value>(&s).unwrap();
    let a = v(pr(1, "Alice", false, "main", &["Ready", "bug"]));
    let d = v(pr(2, "bob", true, "dev", &[]));
    let mut s = sub();
    assert!(pr_subs::passes(&s, &a));
    assert!(!pr_subs::passes(&s, &d), "drafts excluded by default");
    s.draft = "any".into();
    assert!(pr_subs::passes(&s, &d));
    s.draft = "only".into();
    assert!(!pr_subs::passes(&s, &a) && pr_subs::passes(&s, &d));
    s.draft = "any".into();
    s.label = "ready".into();
    assert!(pr_subs::passes(&s, &a) && !pr_subs::passes(&s, &d));
    s.label.clear();
    s.author = "ALICE".into();
    assert!(pr_subs::passes(&s, &a) && !pr_subs::passes(&s, &d));
    s.author.clear();
    s.base = "dev".into();
    assert!(!pr_subs::passes(&s, &a) && pr_subs::passes(&s, &d));
    let mut other = a.clone();
    other["url"] = "https://github.com/evil/x/pull/1".into();
    s.base.clear();
    assert!(!pr_subs::passes(&s, &other), "address must match the repo");
}

#[tokio::test]
async fn ready_and_not_ready() {
    let list = format!(
        "[{},{}]",
        pr(1, "alice", false, "main", &[]),
        pr(2, "bob", false, "main", &[]).replace("APPROVED", "CHANGES_REQUESTED"),
    );
    let r = runner(&list, r#"[{"name":"ci","bucket":"pass"}]"#);
    let got = pr_subs::poll(&r, &Redactor::default(), &sub())
        .await
        .unwrap();
    assert_eq!(got.len(), 2);
    assert!(got[0].ready && got[0].reasons.is_empty());
    assert!(!got[1].ready && !got[1].reasons.is_empty());
}

#[tokio::test]
async fn open_condition_counts_every_match() {
    let list = format!(
        "[{},{}]",
        pr(1, "alice", false, "main", &[]),
        pr(2, "bob", true, "main", &[]),
    );
    let r = runner(&list, "");
    let mut s = sub();
    s.condition = "open".into();
    let got = pr_subs::poll(&r, &Redactor::default(), &s).await.unwrap();
    assert_eq!(got.len(), 1, "draft excluded");
    assert!(got[0].ready);
    assert_eq!(r.exec().count("gh_pr_checks_required"), 0);
}

#[tokio::test]
async fn errors_are_clear() {
    let m = MockExec::new();
    m.script(
        "gh_pr_list_open",
        Err(RunnerError::Exit {
            code: 1,
            stderr: "API rate limit exceeded".into(),
        }),
    );
    let r = Runner::new(m, RunnerPolicy::read_only(), Redactor::default());
    let e = pr_subs::poll(&r, &Redactor::default(), &sub())
        .await
        .unwrap_err();
    assert_eq!(e, "GitHub rate limit; retrying later");
}
