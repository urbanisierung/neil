use neil_storage::*;

fn usage(day: &str, model: &str, side: bool, input: u64) -> UsageDayRow {
    UsageDayRow {
        owner_kind: "session".into(),
        owner_id: "s1".into(),
        day: day.into(),
        model: model.into(),
        sidechain: side,
        input,
        output: 2,
        cache_read: 3,
        cache_write_5m: 4,
        cache_write_1h: 5,
        messages: 1,
        usd_actual: None,
    }
}

#[test]
fn fresh_and_v7_databases_reach_latest_and_rerun_is_noop() {
    let mut c = rusqlite::Connection::open_in_memory().unwrap();
    assert_eq!(migrate(&mut c).unwrap(), 30);
    assert_eq!(migrate(&mut c).unwrap(), 30);
    // a database at version 7
    let mut c = rusqlite::Connection::open_in_memory().unwrap();
    for sql in [
        include_str!("../migrations/0001_init.sql"),
        include_str!("../migrations/0002_profiles.sql"),
        include_str!("../migrations/0003_slack_threads.sql"),
        include_str!("../migrations/0004_local_sessions.sql"),
        include_str!("../migrations/0005_agent.sql"),
        include_str!("../migrations/0006_resume.sql"),
        include_str!("../migrations/0007_subscriptions.sql"),
    ] {
        c.execute_batch(sql).unwrap();
    }
    c.pragma_update(None, "user_version", 7).unwrap();
    assert_eq!(migrate(&mut c).unwrap(), 30);
    assert_eq!(migrate(&mut c).unwrap(), 30);
    for t in ["usage_day", "usage_file", "topics", "ext_prs", "ui_kv"] {
        c.query_row(&format!("SELECT count(*) FROM {t}"), [], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap();
    }
}

#[test]
fn replace_usage_is_idempotent_and_scoped_to_owner() {
    let db = Db::open_in_memory().unwrap();
    let rows = vec![
        usage("2026-01-01", "m", false, 10),
        usage("2026-01-01", "m", true, 7),
    ];
    db.replace_usage("session", "s1", &rows).unwrap();
    db.replace_usage("session", "s1", &rows).unwrap();
    let mut other = usage("2026-01-01", "m", false, 99);
    other.owner_id = "s2".into();
    db.replace_usage("session", "s2", &[other]).unwrap();
    // replacing s1 with fewer rows drops the stale one, leaves s2
    db.replace_usage("session", "s1", &rows[..1]).unwrap();
    let all = db
        .usage_agg(UsageGroup::Owner, "2026-01-01", "2026-01-31")
        .unwrap();
    assert_eq!(all.len(), 2);
    let s1 = all.iter().find(|a| a.key == "s1").unwrap();
    assert_eq!((s1.input, s1.messages), (10, 1));
}

#[test]
fn aggregates_by_day_owner_model_in_range() {
    let db = Db::open_in_memory().unwrap();
    db.replace_usage(
        "session",
        "s1",
        &[
            usage("2026-01-01", "a", false, 1),
            usage("2026-01-02", "a", false, 2),
            usage("2026-01-02", "b", false, 4),
            usage("2026-02-01", "a", false, 100),
        ],
    )
    .unwrap();
    let by_day = db
        .usage_agg(UsageGroup::Day, "2026-01-01", "2026-01-31")
        .unwrap();
    assert_eq!(by_day.iter().map(|a| a.input).sum::<u64>(), 7);
    assert!(
        by_day
            .iter()
            .any(|a| a.key == "2026-01-02" && a.model == "b")
    );
    let by_model = db
        .usage_agg(UsageGroup::Model, "2026-01-01", "2026-01-31")
        .unwrap();
    let a = by_model.iter().find(|x| x.key == "a").unwrap();
    assert_eq!(a.input, 3);
}

#[test]
fn usage_file_roundtrip_and_subscription_rows_accumulate() {
    let db = Db::open_in_memory().unwrap();
    assert!(db.usage_file("/p").unwrap().is_none());
    let f = UsageFileRow {
        path: "/p".into(),
        session_id: "s1".into(),
        size: 10,
        mtime: 20,
        skipped: 1,
        cli_version: Some("2.1.0".into()),
        coverage: "full".into(),
        parsed_at: 30,
    };
    db.put_usage_file(&f).unwrap();
    db.put_usage_file(&UsageFileRow {
        size: 11,
        ..f.clone()
    })
    .unwrap();
    assert_eq!(db.usage_file("/p").unwrap().unwrap().size, 11);
    let mut r = usage("2026-01-01", "", false, 0);
    r.owner_kind = "subscription".into();
    r.owner_id = "sub1".into();
    r.usd_actual = Some(0.0012);
    db.add_usage(&r).unwrap();
    db.add_usage(&r).unwrap();
    let agg = db
        .usage_agg(UsageGroup::Owner, "2026-01-01", "2026-01-01")
        .unwrap();
    assert_eq!(agg[0].messages, 2);
    assert!((agg[0].usd_actual.unwrap() - 0.0024).abs() < 1e-9);
}

#[test]
fn topic_depth_is_two() {
    let db = Db::open_in_memory().unwrap();
    let root = db.create_topic(None, "root", 1).unwrap();
    let child = db.create_topic(Some(root), "child", 2).unwrap();
    assert!(matches!(
        db.create_topic(Some(child), "x", 3),
        Err(StorageError::Conflict)
    ));
    assert!(matches!(
        db.create_topic(Some(999), "x", 3),
        Err(StorageError::NotFound)
    ));
    db.archive_topic(child, 5).unwrap();
    let t = db.list_topics().unwrap();
    assert_eq!(t.len(), 2);
    assert_eq!(
        t.iter().find(|x| x.id == child).unwrap().archived_at,
        Some(5)
    );
}

#[test]
fn user_topic_survives_inherited_and_proposed() {
    let db = Db::open_in_memory().unwrap();
    let a = db.create_topic(None, "a", 1).unwrap();
    let b = db.create_topic(None, "b", 1).unwrap();
    assert!(db.set_session_topic("s", a, "user").unwrap());
    assert!(!db.set_session_topic("s", b, "inherited").unwrap());
    assert!(!db.set_session_topic("s", b, "proposed").unwrap());
    assert_eq!(db.session_topic("s").unwrap(), Some((a, "user".into())));
    assert!(db.set_session_topic("s", b, "user").unwrap());
    assert!(db.set_session_topic("t", a, "proposed").unwrap());
    assert!(db.set_session_topic("t", b, "inherited").unwrap());
    assert_eq!(
        db.session_topic("t").unwrap(),
        Some((b, "inherited".into()))
    );
}

#[test]
fn summaries_and_learnings() {
    let db = Db::open_in_memory().unwrap();
    db.put_session_summary(&SessionSummaryRow {
        session_id: "s".into(),
        text: "mine".into(),
        origin: "user".into(),
        model: "".into(),
        created_at: 1,
    })
    .unwrap();
    db.put_session_summary(&SessionSummaryRow {
        session_id: "s".into(),
        text: "auto".into(),
        origin: "proposed".into(),
        model: "m".into(),
        created_at: 2,
    })
    .unwrap();
    assert_eq!(db.session_summary("s").unwrap().unwrap().text, "mine");
    let id = db
        .add_learning(
            Some("s"),
            None,
            "decision",
            "use X",
            "proposed",
            "summariser",
            1,
        )
        .unwrap();
    db.set_learning_status(id, "accepted", 9).unwrap();
    let l = db.list_learnings(Some("accepted")).unwrap();
    assert_eq!(l.len(), 1);
    assert_eq!(l[0].decided_at, Some(9));
    assert!(db.list_learnings(Some("proposed")).unwrap().is_empty());
    assert!(matches!(
        db.set_learning_status(99, "x", 1),
        Err(StorageError::NotFound)
    ));
    db.delete_learning(id).unwrap();
    assert!(db.list_learnings(None).unwrap().is_empty());
}

fn pr(n: u64, role: &str, title: &str, fetched: i64) -> ExtPrRow {
    ExtPrRow {
        repo: "a/b".into(),
        number: n,
        role: role.into(),
        title: title.into(),
        url: "u".into(),
        author: "me".into(),
        state: "open".into(),
        draft: false,
        updated_at: 1,
        fetched_at: fetched,
    }
}

#[test]
fn ext_prs_upsert_idempotent_list_prune() {
    let db = Db::open_in_memory().unwrap();
    db.upsert_ext_pr(&pr(1, "author", "t", 10)).unwrap();
    db.upsert_ext_pr(&pr(1, "author", "t", 10)).unwrap();
    db.upsert_ext_pr(&pr(1, "review", "t", 10)).unwrap();
    db.upsert_ext_pr(&pr(2, "author", "old", 5)).unwrap();
    assert_eq!(db.list_ext_prs(None).unwrap().len(), 3);
    db.upsert_ext_pr(&pr(1, "author", "new", 11)).unwrap();
    let a = db.list_ext_prs(Some("author")).unwrap();
    assert_eq!(a.len(), 2);
    assert!(a.iter().any(|p| p.title == "new"));
    assert_eq!(db.prune_ext_prs("author", 10).unwrap(), 1);
    assert_eq!(db.list_ext_prs(None).unwrap().len(), 2);
}

#[test]
fn ui_kv_get_set() {
    let db = Db::open_in_memory().unwrap();
    assert_eq!(db.ui_kv_get("k").unwrap(), None);
    db.ui_kv_set("k", "1").unwrap();
    db.ui_kv_set("k", "2").unwrap();
    assert_eq!(db.ui_kv_get("k").unwrap().as_deref(), Some("2"));
}

#[test]
fn ui_kv_list_by_prefix_and_delete() {
    let db = Db::open_in_memory().unwrap();
    for (k, v) in [("a.2", "2"), ("a.1", "1"), ("ab", "x"), ("b.1", "3")] {
        db.ui_kv_set(k, v).unwrap();
    }
    let l = db.ui_kv_list("a.").unwrap();
    assert_eq!(
        l,
        vec![("a.1".into(), "1".into()), ("a.2".into(), "2".into())]
    );
    db.ui_kv_delete("a.1").unwrap();
    assert_eq!(db.ui_kv_list("a.").unwrap().len(), 1);
}

/// A file database has a `query_only` reader: a view setting must go through the writer.
#[test]
fn ui_kv_set_works_on_a_file_database() {
    let d = tempfile::tempdir().unwrap();
    let db = Db::open(&d.path().join("neil.db")).unwrap();
    db.ui_kv_set("ui.last_view", "ledger").unwrap();
    assert_eq!(
        db.ui_kv_get("ui.last_view").unwrap().as_deref(),
        Some("ledger")
    );
}

#[test]
fn ingest_is_idempotent_and_resume_overlap_not_double_counted() {
    use neil_core::ledger::paths::TranscriptFile;
    let d = tempfile::tempdir().unwrap();
    let line = |id: &str, out: u64| {
        format!(
            "{{\"type\":\"assistant\",\"timestamp\":\"2026-03-01T10:00:00Z\",\"version\":\"2.0\",\"message\":{{\"id\":\"{id}\",\"model\":\"m\",\"usage\":{{\"input_tokens\":1,\"output_tokens\":{out}}}}}}}\n"
        )
    };
    let main = d.path().join("main.jsonl");
    let resume = d.path().join("resume.jsonl");
    std::fs::write(&main, line("a", 5) + &line("b", 6)).unwrap();
    std::fs::write(&resume, line("b", 6) + &line("c", 7)).unwrap();
    let files = [
        TranscriptFile {
            path: main.clone(),
            sidechain: false,
        },
        TranscriptFile {
            path: resume,
            sidechain: false,
        },
    ];
    let db = Db::open_in_memory().unwrap();
    let r = db.ingest_session_usage("s1", &files, 0, 100).unwrap();
    assert!(matches!(
        r,
        Ingest::Updated {
            files: 2,
            skipped: 0
        }
    ));
    let snap = |db: &Db| {
        db.usage_agg(UsageGroup::Owner, "2026-03-01", "2026-03-01")
            .unwrap()
    };
    let a = snap(&db);
    assert_eq!((a[0].messages, a[0].output), (3, 18));
    assert_eq!(
        db.ingest_session_usage("s1", &files, 0, 101).unwrap(),
        Ingest::Unchanged
    );
    // changed file: full re-read, same result shape, no duplicates
    std::fs::write(&main, line("a", 5) + &line("b", 6) + &line("d", 1)).unwrap();
    db.ingest_session_usage("s1", &files, 0, 102).unwrap();
    db.ingest_session_usage("s1", &files, 0, 103).unwrap();
    assert_eq!(snap(&db)[0].messages, 4);
    assert_eq!(
        db.usage_file(&main.to_string_lossy())
            .unwrap()
            .unwrap()
            .coverage,
        "full"
    );
    let none = [TranscriptFile {
        path: d.path().join("nope"),
        sidechain: false,
    }];
    assert_eq!(
        db.ingest_session_usage("s2", &none, 0, 1).unwrap(),
        Ingest::NoFiles
    );
}

#[test]
fn diary_edits_and_lists() {
    let db = Db::open_in_memory().unwrap();
    let t = db.create_topic(None, "payments", 1).unwrap();
    db.set_session_topic("s1", t, "proposed").unwrap();
    assert_eq!(db.list_session_topics().unwrap().len(), 1);
    assert!(db.clear_session_topic("s1").unwrap());
    assert!(!db.clear_session_topic("s1").unwrap());
    let id = db
        .add_learning(None, None, "learning", "old", "proposed", "user", 3)
        .unwrap();
    db.set_learning_text(id, "new").unwrap();
    assert_eq!(db.list_learnings(None).unwrap()[0].text, "new");
    assert!(db.set_learning_text(id + 9, "x").is_err());
    db.put_session_summary(&neil_storage::SessionSummaryRow {
        session_id: "s1".into(),
        text: "t".into(),
        origin: "proposed".into(),
        model: "m".into(),
        created_at: 1,
    })
    .unwrap();
    assert_eq!(db.list_session_summaries().unwrap().len(), 1);
    assert!(db.delete_session_summary("s1").unwrap());
    assert!(db.session_summary("s1").unwrap().is_none());
}

#[test]
fn watch_prs_upsert_list_prune() {
    let t = tempfile::tempdir().unwrap();
    let db = neil_storage::Db::open(&t.path().join("n.db")).unwrap();
    let row = |n: u64, ready: bool, at: i64| neil_storage::WatchPrRow {
        repo: "acme/api".into(),
        number: n,
        source: "watch".into(),
        title: format!("PR {n}"),
        url: format!("https://github.com/acme/api/pull/{n}"),
        author: "alice".into(),
        mine: n == 2,
        draft: false,
        head_sha: "a".repeat(40),
        ready,
        reasons: if ready {
            String::new()
        } else {
            "behind base".into()
        },
        updated_at: n as i64,
        fetched_at: at,
    };
    db.upsert_watch_pr(&row(1, false, 10)).unwrap();
    db.upsert_watch_pr(&row(2, true, 10)).unwrap();
    db.upsert_watch_pr(&row(1, true, 20)).unwrap();
    let l = db.list_watch_prs().unwrap();
    assert_eq!(l.len(), 2);
    assert!(l.iter().all(|r| r.ready));
    assert!(l.iter().any(|r| r.mine));
    assert_eq!(db.prune_watch_prs("acme/api", 20).unwrap(), 1);
    assert_eq!(db.list_watch_prs().unwrap()[0].number, 1);
    assert_eq!(db.retain_watch_repos(&["other/x".into()]).unwrap(), 1);
    assert!(db.list_watch_prs().unwrap().is_empty());
}
