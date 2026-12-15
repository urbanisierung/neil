//! The Run reads through the runner with scripted output (demo data only).
use neil_core::RepoSlug;
use neil_core::run::RunSpec;
use neil_runner::{MockExec, Redactor, Runner, RunnerPolicy};

const RUNS: &str = r#"[{"databaseId":42,"name":"CI","status":"completed","conclusion":"failure","headBranch":"main","headSha":"0123456789abcdef0123456789abcdef01234567","event":"push","createdAt":"2026-12-01T10:00:00Z","url":"https://github.com/acme/widgets/actions/runs/42"}]"#;
const WFS: &str = r#"[{"id":7,"name":"CI","path":".github/workflows/ci.yml","state":"active"},{"id":9,"name":"Nightly","path":".github/workflows/nightly.yml","state":"active"}]"#;

fn runner(m: MockExec) -> Runner<MockExec> {
    Runner::new(m, RunnerPolicy::read_only(), Redactor::default())
}

fn repo() -> RepoSlug {
    "acme/widgets".parse().unwrap()
}

fn spec(w: Option<&str>) -> RunSpec {
    RunSpec {
        workflow: w.map(str::to_string),
        branch: "main".into(),
    }
}

#[tokio::test]
async fn a_read_lists_runs_without_asking_for_workflows() {
    let m = MockExec::new();
    m.ok("gh_run_list", RUNS);
    let r = runner(m);
    let got = neil_github::run::read(&r, &repo(), &spec(Some("CI")))
        .await
        .unwrap();
    assert_eq!(got.runs.len(), 1);
    assert!(got.note.is_none());
}

#[tokio::test]
async fn an_empty_read_names_the_unknown_workflow() {
    let m = MockExec::new();
    m.ok("gh_run_list", "[]").ok("gh_workflow_list", WFS);
    let r = runner(m);
    let got = neil_github::run::read(&r, &repo(), &spec(Some("deploy")))
        .await
        .unwrap();
    assert!(got.runs.is_empty());
    assert_eq!(
        got.note.as_deref(),
        Some("no workflow named deploy; known: CI, Nightly")
    );
}

#[tokio::test]
async fn an_empty_read_of_a_known_workflow_says_no_run_yet() {
    let m = MockExec::new();
    m.ok("gh_run_list", "[]").ok("gh_workflow_list", WFS);
    let got = neil_github::run::read(&runner(m), &repo(), &spec(Some("nightly.yml")))
        .await
        .unwrap();
    assert_eq!(
        got.note.as_deref(),
        Some("no run of nightly.yml on main yet")
    );
    let m = MockExec::new();
    m.ok("gh_run_list", "[]");
    let got = neil_github::run::read(&runner(m), &repo(), &spec(None))
        .await
        .unwrap();
    assert_eq!(got.note.as_deref(), Some("no run on main yet"));
}

#[tokio::test]
async fn a_failed_log_is_cleaned_and_names_its_step() {
    let m = MockExec::new();
    m.ok(
        "gh_run_log_failed",
        "test\tcargo test\t2026-12-01T10:00:01Z \u{1b}[31merror\u{1b}[0m: boom\n",
    );
    let r = runner(m);
    let log = neil_github::run::failed_log(&r, &repo(), 42).await.unwrap();
    assert_eq!(log, "test · cargo test │ error: boom\n");
    assert_eq!(
        neil_github::run::failed_step(&r, &repo(), 42)
            .await
            .as_deref(),
        Some("test · cargo test")
    );
}

#[tokio::test]
async fn a_bad_answer_is_an_error_not_an_empty_list() {
    let m = MockExec::new();
    m.ok("gh_run_list", "not json");
    assert!(
        neil_github::run::read(&runner(m), &repo(), &spec(None))
            .await
            .is_err()
    );
}
