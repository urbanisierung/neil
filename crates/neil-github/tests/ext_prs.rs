//! The external PR poller: `gh search prs` -> `ext_prs` (hub plan 3 §3.3, S7).
use neil_github::ext_prs::{self, KV_PAUSED, KV_SIGNED_OUT, Outcome};
use neil_runner::{MockExec, Output, Redactor, Runner, RunnerError, RunnerPolicy};
use neil_storage::Db;

fn runner(m: MockExec) -> Runner<MockExec> {
    Runner::new(m, RunnerPolicy::read_only(), Redactor::default())
}

fn pr(repo: &str, n: u64, title: &str) -> String {
    format!(
        r#"{{"number":{n},"repository":{{"nameWithOwner":"{repo}"}},"title":"{title}","url":"https://github.com/{repo}/pull/{n}","author":{{"login":"me"}},"state":"open","isDraft":false,"updatedAt":"2026-01-02T03:04:05Z"}}"#
    )
}

fn fail(stderr: &str) -> Result<Output, RunnerError> {
    Err(RunnerError::Exit {
        code: 1,
        stderr: stderr.into(),
    })
}

const TOKEN: &str = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";

#[tokio::test]
async fn rows_are_stored_and_a_token_in_a_title_is_masked() {
    let db = Db::open_in_memory().unwrap();
    let m = MockExec::new();
    m.ok(
        "gh_search_prs",
        &format!("[{}]", pr("acme/api", 5, &format!("fix {TOKEN} leak"))),
    );
    let o = ext_prs::poll(&db, &runner(m), &Redactor::default(), 1000).await;
    assert_eq!(o, Outcome::Updated);
    let rows = db.list_ext_prs(None).unwrap();
    // the same mock answers both searches: one row per role
    assert_eq!(rows.len(), 2);
    let r = rows.iter().find(|r| r.role == "author").unwrap();
    assert_eq!(
        (r.repo.as_str(), r.number, r.author.as_str()),
        ("acme/api", 5, "me")
    );
    assert_eq!(r.url, "https://github.com/acme/api/pull/5");
    assert_eq!(r.fetched_at, 1000);
    assert!(r.updated_at > 1_700_000_000);
    assert!(!r.title.contains(TOKEN), "{}", r.title);
    assert!(r.title.contains("fix"));
}

#[tokio::test]
async fn a_row_that_left_the_result_set_is_pruned() {
    let db = Db::open_in_memory().unwrap();
    let m = MockExec::new();
    m.ok(
        "gh_search_prs",
        &format!("[{},{}]", pr("acme/api", 1, "a"), pr("acme/api", 2, "b")),
    );
    ext_prs::poll(&db, &runner(m), &Redactor::default(), 1000).await;
    assert_eq!(db.list_ext_prs(Some("author")).unwrap().len(), 2);
    let m = MockExec::new();
    m.ok("gh_search_prs", &format!("[{}]", pr("acme/api", 2, "b")));
    ext_prs::poll(&db, &runner(m), &Redactor::default(), 2000).await;
    let rows = db.list_ext_prs(Some("author")).unwrap();
    assert_eq!(rows.iter().map(|r| r.number).collect::<Vec<_>>(), [2]);
}

#[tokio::test]
async fn rate_limit_keeps_rows_and_sets_paused_until() {
    let db = Db::open_in_memory().unwrap();
    let m = MockExec::new();
    m.ok("gh_search_prs", &format!("[{}]", pr("acme/api", 1, "a")));
    ext_prs::poll(&db, &runner(m), &Redactor::default(), 1000).await;
    let m = MockExec::new();
    m.script(
        "gh_search_prs",
        fail("gh: API rate limit exceeded for user (HTTP 403)"),
    );
    let o = ext_prs::poll(&db, &runner(m), &Redactor::default(), 2000).await;
    let Outcome::Paused { until } = o else {
        panic!("{o:?}")
    };
    assert!(until > 2000);
    assert_eq!(db.list_ext_prs(None).unwrap().len(), 2, "old rows stay");
    assert_eq!(
        db.ui_kv_get(KV_PAUSED).unwrap().as_deref(),
        Some(until.to_string().as_str())
    );
    // while paused, no call is made at all
    let m = MockExec::new();
    let r = runner(m);
    let o = ext_prs::poll(&db, &r, &Redactor::default(), 2001).await;
    assert_eq!(o, Outcome::Paused { until });
    assert_eq!(r.exec().count("gh_search_prs"), 0);
    // after it, polling goes on and clears the pause
    let m = MockExec::new();
    m.ok("gh_search_prs", "[]");
    let o = ext_prs::poll(&db, &runner(m), &Redactor::default(), until + 1).await;
    assert_eq!(o, Outcome::Updated);
    assert_eq!(db.ui_kv_get(KV_PAUSED).unwrap().as_deref(), Some(""));
    assert!(db.list_ext_prs(None).unwrap().is_empty());
}

#[tokio::test]
async fn gh_missing_or_signed_out_is_flagged_and_keeps_rows() {
    let db = Db::open_in_memory().unwrap();
    let m = MockExec::new();
    m.ok("gh_search_prs", &format!("[{}]", pr("acme/api", 1, "a")));
    ext_prs::poll(&db, &runner(m), &Redactor::default(), 1000).await;
    for err in [
        Err(RunnerError::Io("No such file or directory".into())),
        fail("To get started with GitHub CLI, please run:  gh auth login"),
    ] {
        let m = MockExec::new();
        m.script("gh_search_prs", err);
        let o = ext_prs::poll(&db, &runner(m), &Redactor::default(), 2000).await;
        assert_eq!(o, Outcome::SignedOut);
        assert_eq!(db.ui_kv_get(KV_SIGNED_OUT).unwrap().as_deref(), Some("1"));
        assert_eq!(db.list_ext_prs(None).unwrap().len(), 2);
    }
    let m = MockExec::new();
    m.ok("gh_search_prs", "[]");
    ext_prs::poll(&db, &runner(m), &Redactor::default(), 3000).await;
    assert_eq!(db.ui_kv_get(KV_SIGNED_OUT).unwrap().as_deref(), Some(""));
}

#[tokio::test]
async fn unusable_rows_are_skipped_and_bad_json_prunes_nothing() {
    let db = Db::open_in_memory().unwrap();
    let m = MockExec::new();
    m.ok(
        "gh_search_prs",
        &format!(
            r#"[{},{{"number":0}},{{"number":3,"repository":{{"nameWithOwner":"-x/y"}},"title":"t","url":"https://evil.example/x","author":{{"login":"a"}},"state":"open","isDraft":false,"updatedAt":"2026-01-02T03:04:05Z"}}]"#,
            pr("acme/api", 1, "ok")
        ),
    );
    ext_prs::poll(&db, &runner(m), &Redactor::default(), 1000).await;
    assert_eq!(db.list_ext_prs(Some("review")).unwrap().len(), 1);
    let m = MockExec::new();
    m.ok("gh_search_prs", "not json");
    ext_prs::poll(&db, &runner(m), &Redactor::default(), 2000).await;
    assert_eq!(db.list_ext_prs(None).unwrap().len(), 2);
}

#[test]
fn invisible_format_characters_in_a_title_are_stripped() {
    let json = format!(
        "[{}]",
        pr(
            "acme/api",
            5,
            "merge\\u202Eevil\\u00AD\\u061C\\u180E\\u2066 now\\udb40\\udc41"
        )
    );
    let rows = ext_prs::parse_search(&json, "author", 1000, &Redactor::default()).unwrap();
    assert_eq!(rows[0].title, "mergeevil now");
}
