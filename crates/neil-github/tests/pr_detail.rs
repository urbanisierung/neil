//! The reader of the pull-request pane (stage-spec §6.3): fixture JSON in, a `PrDetail`
//! out; read-only shapes only; text from GitHub cleaned and redacted.
use neil_core::PrRef;
use neil_github::pr_detail::{self, parse_checks, parse_diff, parse_view};
use neil_runner::{MockExec, Output, Redactor, Runner, RunnerError, RunnerPolicy};

fn exit(stderr: &str) -> Result<Output, RunnerError> {
    Ok(Output {
        code: 1,
        stdout: String::new(),
        stderr: stderr.into(),
    })
}

const VIEW: &str = r#"{
  "headRefOid": "0123456789abcdef0123456789abcdef01234567",
  "body": "Adds a retry cap.\u001b[31m red\u001b[0m\r\nSecond line",
  "files": [
    {"path": "src/webhook.rs", "additions": 12, "deletions": 3},
    {"path": "docs/API.md", "additions": 4, "deletions": 0}
  ],
  "comments": [
    {"author": {"login": "reviewer"}, "body": "please cap the retries"},
    {"author": {"login": "bot"}, "body": "coverage 91%"}
  ],
  "commits": [
    {"oid": "aaaaaaaaaaaaaaaa", "messageHeadline": "cap retries", "authors": [{"login": "dev"}]},
    {"oid": "bbbbbbbbbbbbbbbb", "messageHeadline": "doc the header", "authors": []}
  ],
  "latestReviews": [{"author": {"login": "reviewer"}, "state": "COMMENTED"}]
}"#;

const DIFF: &str = "diff --git a/src/webhook.rs b/src/webhook.rs\nindex 1..2 100644\n--- a/src/webhook.rs\n+++ b/src/webhook.rs\n@@ -1,2 +1,3 @@\n fn a() {}\n+\tfn b() {}\ndiff --git a/docs/API.md b/docs/API.md\n--- a/docs/API.md\n+++ b/docs/API.md\n@@ -1 +1,2 @@\n+x\n";

fn pr() -> PrRef {
    PrRef {
        repo: "acme/api".parse().unwrap(),
        number: 7,
    }
}

#[test]
fn view_parses_into_the_detail() {
    let d = parse_view(VIEW).unwrap();
    assert_eq!(d.head_sha, "0123456789abcdef0123456789abcdef01234567");
    assert_eq!(d.body, "Adds a retry cap. red\nSecond line");
    assert_eq!(d.files.len(), 2);
    assert_eq!(
        (
            d.files[0].path.as_str(),
            d.files[0].additions,
            d.files[0].deletions
        ),
        ("src/webhook.rs", 12, 3)
    );
    assert_eq!(d.comments.len(), 2);
    assert_eq!(d.comments[0].author, "reviewer");
    assert_eq!(d.commits[0].sha, "aaaaaaa");
    assert_eq!(d.commits[1].author, "");
    assert_eq!(d.reviewers[0].state, "COMMENTED");
}

#[test]
fn bad_json_is_a_short_reason() {
    assert_eq!(
        parse_view("<html>").unwrap_err(),
        "GitHub answered with something unexpected"
    );
    assert!(parse_checks("nope").is_empty());
}

#[test]
fn checks_parse() {
    let c = parse_checks(
        r#"[{"name":"test","state":"SUCCESS","bucket":"pass"},{"name":"lint","bucket":"fail"}]"#,
    );
    assert_eq!(c.len(), 2);
    assert_eq!((c[1].name.as_str(), c[1].bucket.as_str()), ("lint", "fail"));
}

#[test]
fn diff_splits_by_file() {
    let f = parse_diff(DIFF);
    assert_eq!(f.len(), 2);
    assert_eq!(f[0].0, "src/webhook.rs");
    assert_eq!(f[1].0, "docs/API.md");
    assert!(f[0].1.iter().any(|l| l == "+    fn b() {}"), "{:?}", f[0].1);
    assert_eq!(f[1].1.last().map(String::as_str), Some("+x"));
}

#[tokio::test]
async fn load_joins_view_checks_and_diff_with_read_only_shapes() {
    let m = MockExec::new();
    m.ok("gh_pr_detail", VIEW)
        .ok("gh_pr_checks", r#"[{"name":"test","bucket":"pass"}]"#)
        .ok("gh_pr_diff", DIFF);
    let r = Runner::new(m, RunnerPolicy::read_only(), Redactor::default());
    let d = pr_detail::load(&r, &pr()).await.unwrap();
    assert_eq!(d.files[0].patch.len(), 7);
    assert_eq!(d.files[1].patch.len(), 5);
    assert_eq!(d.checks.len(), 1);
    assert_eq!(d.diff_note, "");
}

#[tokio::test]
async fn a_failed_diff_keeps_the_files_and_says_why() {
    let m = MockExec::new();
    m.ok("gh_pr_detail", VIEW).ok("gh_pr_checks", "[]");
    m.script("gh_pr_diff", exit("HTTP 502"));
    let r = Runner::new(m, RunnerPolicy::read_only(), Redactor::default());
    let d = pr_detail::load(&r, &pr()).await.unwrap();
    assert_eq!(d.files.len(), 2);
    assert!(d.files[0].patch.is_empty());
    assert!(!d.diff_note.is_empty());
}

#[tokio::test]
async fn a_failed_view_is_the_error() {
    let m = MockExec::new();
    m.script("gh_pr_detail", exit("HTTP 404"));
    let r = Runner::new(m, RunnerPolicy::read_only(), Redactor::default());
    let e = pr_detail::load(&r, &pr()).await.unwrap_err();
    assert!(!e.is_empty());
}
