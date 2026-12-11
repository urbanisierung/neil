use neil_core::{Light, NewEvent, SessionId};
use neil_storage::*;
use serde_json::json;

fn sess(parent: Option<&SessionId>) -> SessionRow {
    SessionRow {
        id: SessionId::new(),
        parent_id: parent.cloned(),
        env_id: "default".into(),
        repo: Some("a/b".into()),
        title: "t".into(),
        status: SessionStatus::Queued,
        state: "unknown".into(),
        light: Light::Unknown,
        pid: None,
        cloud_session_id: None,
        prompt_sha: "x".into(),
        created_at: 1,
        updated_at: 1,
        archived_at: None,
        profile: "default".into(),
        location: "cloud".into(),
        work_dir: None,
        agent: "claude".into(),
    }
}

#[test]
fn wal_on_file_db() {
    let d = tempfile::tempdir().unwrap();
    let db = Db::open(&d.path().join("n.db")).unwrap();
    let mode: String = db.with_conn(|c| {
        c.pragma_query_value(None, "journal_mode", |r| r.get(0))
            .unwrap()
    });
    assert_eq!(mode, "wal");
}

#[test]
fn migrate_idempotent_and_newer_refused() {
    let mut c = rusqlite::Connection::open_in_memory().unwrap();
    assert_eq!(migrate(&mut c).unwrap(), 30);
    assert_eq!(migrate(&mut c).unwrap(), 30);
    c.pragma_update(None, "user_version", 99).unwrap();
    assert!(matches!(
        migrate(&mut c),
        Err(StorageError::Migration { from: 99, .. })
    ));
}

#[test]
fn session_crud_cas_and_tree() {
    let db = Db::open_in_memory().unwrap();
    let p = sess(None);
    db.insert_session(&p).unwrap();
    let c = sess(Some(&p.id));
    db.insert_session(&c).unwrap();
    assert_eq!(db.get_session(&p.id).unwrap(), p);
    assert!(matches!(
        db.get_session(&SessionId::new()),
        Err(StorageError::NotFound)
    ));
    db.update_status(&p.id, SessionStatus::Queued, SessionStatus::Running)
        .unwrap();
    assert!(matches!(
        db.update_status(&p.id, SessionStatus::Queued, SessionStatus::Failed),
        Err(StorageError::Conflict)
    ));
    assert!(matches!(
        db.update_status(
            &SessionId::new(),
            SessionStatus::Queued,
            SessionStatus::Failed
        ),
        Err(StorageError::NotFound)
    ));
    db.set_rule_state(&p.id, "needs_me", Light::Red).unwrap();
    db.set_pid(&p.id, Some(42)).unwrap();
    let g = db.get_session(&p.id).unwrap();
    assert_eq!(
        (g.state.as_str(), g.light, g.pid, g.status),
        ("needs_me", Light::Red, Some(42), SessionStatus::Running)
    );
    let kids = db
        .list_sessions(SessionFilter {
            parent: Some(p.id.clone()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(kids.len(), 1);
    assert_eq!(kids[0].id, c.id);
    db.archive(&c.id, 99).unwrap();
    assert_eq!(db.list_sessions(SessionFilter::default()).unwrap().len(), 1);
    let all = db
        .list_sessions(SessionFilter {
            include_archived: true,
            parent: None,
        })
        .unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(db.get_session(&c.id).unwrap().archived_at, Some(99));
}

#[test]
fn fk_enforced() {
    let db = Db::open_in_memory().unwrap();
    let e = NewEvent {
        session_id: SessionId::new(),
        kind: "x".into(),
        data: json!({}),
    };
    assert!(matches!(
        db.append_event(&e, 1),
        Err(StorageError::Sqlite(_))
    ));
    let mut s = sess(Some(&SessionId::new()));
    s.parent_id = Some(SessionId::new());
    assert!(db.insert_session(&s).is_err());
}

#[test]
fn events_ordered_and_since() {
    let db = Db::open_in_memory().unwrap();
    let s = sess(None);
    db.insert_session(&s).unwrap();
    let ids: Vec<i64> = (0..3)
        .map(|i| {
            db.append_event(
                &NewEvent {
                    session_id: s.id.clone(),
                    kind: format!("k{i}"),
                    data: json!({"i": i}),
                },
                10 + i,
            )
            .unwrap()
            .id
        })
        .collect();
    assert!(ids.windows(2).all(|w| w[0] < w[1]));
    let all = db.events_since(&s.id, 0).unwrap();
    assert_eq!(
        all.iter().map(|e| e.kind.as_str()).collect::<Vec<_>>(),
        ["k0", "k1", "k2"]
    );
    assert_eq!(db.events_since(&s.id, ids[0]).unwrap().len(), 2);
    assert_eq!(all[1].data, json!({"i": 1}));
}

#[test]
fn prs_threads_overlay() {
    let db = Db::open_in_memory().unwrap();
    let s = sess(None);
    db.insert_session(&s).unwrap();
    let mut p = PrTrackerRow {
        session_id: s.id.clone(),
        repo: "a/b".into(),
        number: 7,
        stage: "open".into(),
        problems: json!([]),
        snapshot: json!({"x": 1}),
        updated_at: 5,
    };
    db.upsert_pr(&p).unwrap();
    p.stage = "review".into();
    db.upsert_pr(&p).unwrap();
    let got = db.prs_for(&s.id).unwrap();
    assert_eq!(got, vec![p]);

    let t = ThreadRow {
        session_id: s.id.clone(),
        bridge: "slack".into(),
        external_id: "T1".into(),
        unread: 2,
        updated_at: 1,
    };
    db.upsert_thread(&t).unwrap();
    db.upsert_thread(&ThreadRow {
        external_id: "T2".into(),
        unread: 1,
        ..t.clone()
    })
    .unwrap();
    assert_eq!(db.unread_count(&s.id).unwrap(), 3);
    db.mark_read(&s.id).unwrap();
    assert_eq!(db.unread_count(&s.id).unwrap(), 0);

    assert!(!db.get_overlay(&s.id).unwrap().pinned);
    let o = OverlayRow {
        session_id: s.id.clone(),
        pinned: true,
        muted: false,
        note: Some("hi".into()),
        snooze_until: Some(9),
    };
    db.set_overlay(&o).unwrap();
    assert_eq!(db.get_overlay(&s.id).unwrap(), o);
}

#[test]
fn unarchive_restores_an_ended_status_and_refuses_others() {
    let db = Db::open_in_memory().unwrap();
    let s = sess(None);
    db.insert_session(&s).unwrap();
    // not archived → conflict, nothing changes
    assert!(matches!(
        db.unarchive(&s.id, SessionStatus::Exited),
        Err(StorageError::Conflict)
    ));
    db.archive(&s.id, 50).unwrap();
    // only an ended status can be restored
    for bad in [
        SessionStatus::Queued,
        SessionStatus::Spawning,
        SessionStatus::Running,
        SessionStatus::Archived,
    ] {
        assert!(matches!(
            db.unarchive(&s.id, bad),
            Err(StorageError::Conflict)
        ));
    }
    db.unarchive(&s.id, SessionStatus::Terminated).unwrap();
    let r = db.get_session(&s.id).unwrap();
    assert_eq!((r.status, r.archived_at), (SessionStatus::Terminated, None));
    assert!(matches!(
        db.unarchive(&s.id, SessionStatus::Exited),
        Err(StorageError::Conflict)
    ));
    assert!(matches!(
        db.unarchive(&"ghost".parse().unwrap(), SessionStatus::Exited),
        Err(StorageError::NotFound)
    ));
}

#[test]
fn recent_events_newest_first_across_sessions() {
    let db = Db::open_in_memory().unwrap();
    let (a, b) = (sess(None), sess(None));
    db.insert_session(&a).unwrap();
    db.insert_session(&b).unwrap();
    let put = |s: &SessionRow, kind: &str, ts: i64| {
        db.append_event(
            &NewEvent {
                session_id: s.id.clone(),
                kind: kind.into(),
                data: json!({"n": ts}),
            },
            ts,
        )
        .unwrap()
    };
    put(&a, "notify.sent", 1);
    put(&b, "vt.stall", 2);
    put(&b, "notify.sent", 3);
    put(&a, "notify.failed", 4);
    put(&a, "notify.sent", 5);
    let got = db
        .recent_events(&["notify.sent", "notify.failed"], 3)
        .unwrap();
    let ns: Vec<_> = got.iter().map(|e| e.data["n"].as_i64().unwrap()).collect();
    assert_eq!(ns, vec![5, 4, 3]);
    assert_eq!(got[2].session_id, b.id);
    assert_eq!(db.recent_events(&["vt.stall"], 10).unwrap().len(), 1);
    assert!(
        db.recent_events(&[], 10).unwrap().is_empty(),
        "no kinds, no rows"
    );
    assert!(db.recent_events(&["notify.sent"], 0).unwrap().is_empty());
}

#[test]
fn profile_column_and_cloud_session_id_set_once() {
    let db = Db::open_in_memory().unwrap();
    let mut s = sess(None);
    s.profile = "work".into();
    db.insert_session(&s).unwrap();
    let r = db.get_session(&s.id).unwrap();
    assert_eq!(r.profile, "work");
    assert!(db.set_cloud_session_id(&s.id, "session_aaaaaaaa").unwrap());
    assert!(!db.set_cloud_session_id(&s.id, "session_bbbbbbbb").unwrap());
    assert_eq!(
        db.get_session(&s.id).unwrap().cloud_session_id.as_deref(),
        Some("session_aaaaaaaa")
    );
}

#[test]
fn set_profile_moves_a_row_and_keeps_updated_at() {
    let db = Db::open_in_memory().unwrap();
    let s = sess(None);
    db.insert_session(&s).unwrap();
    db.set_profile(&s.id, "work").unwrap();
    let r = db.get_session(&s.id).unwrap();
    assert_eq!((r.profile.as_str(), r.updated_at), ("work", s.updated_at));
    assert!(db.set_profile(&SessionId::new(), "x").is_err());
}

#[test]
fn v1_database_migrates_to_default_profile() {
    let mut c = rusqlite::Connection::open_in_memory().unwrap();
    c.execute_batch(include_str!("../migrations/0001_init.sql"))
        .unwrap();
    c.pragma_update(None, "user_version", 1).unwrap();
    c.execute(
        "INSERT INTO sessions(id,env_id,title,status,prompt_sha,created_at,updated_at) VALUES ('s1','default','t','exited','',1,1)",
        [],
    )
    .unwrap();
    assert_eq!(migrate(&mut c).unwrap(), 30);
    let p: String = c
        .query_row("SELECT profile FROM sessions WHERE id='s1'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(p, "default");
}

#[test]
fn v3_database_migrates_to_cloud_location() {
    let mut c = rusqlite::Connection::open_in_memory().unwrap();
    migrate(&mut c).unwrap();
    c.execute(
        "INSERT INTO sessions(id,env_id,title,status,prompt_sha,created_at,updated_at) VALUES ('s1','default','t','exited','',1,1)",
        [],
    )
    .unwrap();
    let (l, d): (String, Option<String>) = c
        .query_row(
            "SELECT location, work_dir FROM sessions WHERE id='s1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((l.as_str(), d), ("cloud", None));
}

#[test]
fn recent_models_are_newest_first_and_distinct() {
    let db = Db::open_in_memory().unwrap();
    let (a, b, c) = (sess(None), sess(None), sess(None));
    for x in [&a, &b, &c] {
        db.insert_session(x).unwrap();
    }
    db.set_resume_launch(&a.id, Some("opus"), &[]).unwrap();
    db.set_resume_launch(&b.id, Some("haiku"), &[]).unwrap();
    db.set_resume_launch(&c.id, Some("opus"), &[]).unwrap();
    assert_eq!(db.recent_models(5).unwrap(), ["opus", "haiku"]);
    assert_eq!(db.recent_models(1).unwrap(), ["opus"]);
}

#[test]
fn resume_info_roundtrip() {
    let db = Db::open_in_memory().unwrap();
    let s = sess(None);
    db.insert_session(&s).unwrap();
    assert!(db.resume_info(&s.id).unwrap().is_none());
    db.set_resume_claude_id(&s.id, "abc").unwrap();
    db.set_resume_proc(&s.id, 12, Some(77)).unwrap();
    let r = db.resume_info(&s.id).unwrap().unwrap();
    assert_eq!(
        (r.claude_session_id.as_str(), r.pid, r.pid_start, r.state),
        ("abc", Some(12), Some(77), ResumeState::None)
    );
    db.set_resume_state(&s.id, ResumeState::Resumable, "")
        .unwrap();
    db.set_resume_state(&s.id, ResumeState::NotResumable, "still running")
        .unwrap();
    let r = db.resume_info(&s.id).unwrap().unwrap();
    assert_eq!(
        (r.state, r.reason.as_str()),
        (ResumeState::NotResumable, "still running")
    );
    // a session without a claude id still gets a state row
    let t = sess(None);
    db.insert_session(&t).unwrap();
    db.set_resume_state(&t.id, ResumeState::NotResumable, "cloud")
        .unwrap();
    assert!(
        db.resume_info(&t.id)
            .unwrap()
            .unwrap()
            .claude_session_id
            .is_empty()
    );
    assert_eq!(db.list_resume(ResumeState::NotResumable).unwrap().len(), 2);
    // `--add-dir` folders survive for `claude --resume`
    assert!(db.resume_info(&s.id).unwrap().unwrap().add_dirs.is_empty());
    db.set_resume_add_dirs(&s.id, &["/w/acme/api".into()])
        .unwrap();
    let r = db.resume_info(&s.id).unwrap().unwrap();
    assert_eq!(r.add_dirs, vec!["/w/acme/api".to_string()]);
    assert_eq!(r.claude_session_id, "abc");
    // the session profile, its instructions and permission mode survive too
    assert_eq!(r.profile, None);
    assert!(db.profiled_sessions().unwrap().is_empty());
    db.set_resume_profile(&s.id, "investigate", Some("Read first."), Some("plan"))
        .unwrap();
    db.set_resume_profile(&t.id, "", None, None).unwrap();
    let r = db.resume_info(&s.id).unwrap().unwrap();
    assert_eq!(r.profile.as_deref(), Some("investigate"));
    assert_eq!(r.append_prompt.as_deref(), Some("Read first."));
    assert_eq!(r.permission_mode.as_deref(), Some("plan"));
    assert_eq!(r.add_dirs, vec!["/w/acme/api".to_string()]);
    assert_eq!(db.profiled_sessions().unwrap().len(), 2);
    assert_eq!(
        db.recent_session_profiles().unwrap(),
        vec![String::new(), "investigate".to_string()]
    );
}

#[test]
fn find_by_cloud_session_id_covers_archived_and_both_prefixes() {
    let db = Db::open_in_memory().unwrap();
    let mut a = sess(None);
    a.cloud_session_id = Some("session_01AbCdEfGhIj".into());
    db.insert_session(&a).unwrap();
    let mut b = sess(None);
    b.cloud_session_id = Some("cse_01ZzYyXxWwVv".into());
    db.insert_session(&b).unwrap();
    db.archive(&b.id, 5).unwrap();
    db.insert_session(&sess(None)).unwrap();
    let got = db.find_by_cloud_session_id("session_01AbCdEfGhIj").unwrap();
    assert_eq!(got.unwrap().id, a.id);
    // the same session under its other spelling
    let got = db.find_by_cloud_session_id("cse_01AbCdEfGhIj").unwrap();
    assert_eq!(got.unwrap().id, a.id);
    let got = db.find_by_cloud_session_id("session_01ZzYyXxWwVv").unwrap();
    let got = got.unwrap();
    assert_eq!((got.id, got.archived_at), (b.id, Some(5)));
    assert!(
        db.find_by_cloud_session_id("session_nothing12")
            .unwrap()
            .is_none()
    );
}

#[test]
fn find_by_discovery_key_matches_the_prompt_sha_column() {
    let db = Db::open_in_memory().unwrap();
    let mut a = sess(None);
    a.prompt_sha = "branch:acme/api#claude/x".into();
    db.insert_session(&a).unwrap();
    db.insert_session(&sess(None)).unwrap();
    let got = db
        .find_by_discovery_key("branch:acme/api#claude/x")
        .unwrap();
    assert_eq!(got.unwrap().id, a.id);
    assert!(
        db.find_by_discovery_key("branch:acme/api#claude/y")
            .unwrap()
            .is_none()
    );
}

#[test]
fn last_change_and_last_seen() {
    let db = Db::open_in_memory().unwrap();
    let (a, b) = (sess(None), sess(None));
    db.insert_session(&a).unwrap();
    db.insert_session(&b).unwrap();
    let ev = |id: &SessionId| NewEvent {
        session_id: id.clone(),
        kind: "x".into(),
        data: json!({}),
    };
    db.append_event(&ev(&a.id), 10).unwrap();
    db.append_event(&ev(&a.id), 30).unwrap();
    let lc = db.last_change_all().unwrap();
    assert_eq!(lc.get(&a.id), Some(&30));
    assert!(!lc.contains_key(&b.id));
    assert!(db.last_seen_all().unwrap().is_empty());
    db.set_last_seen(&[(a.id.clone(), 50), (b.id.clone(), 7)])
        .unwrap();
    // never moves back
    db.set_last_seen(&[(a.id.clone(), 40)]).unwrap();
    let ls = db.last_seen_all().unwrap();
    assert_eq!((ls.get(&a.id), ls.get(&b.id)), (Some(&50), Some(&7)));
}

#[test]
fn latest_event_data_all_matches_latest_event() {
    let db = Db::open_in_memory().unwrap();
    let (a, b, c) = (sess(None), sess(None), sess(None));
    for s in [&a, &b, &c] {
        db.insert_session(s).unwrap();
    }
    let ev = |id: &SessionId, kind: &str, n: i64| NewEvent {
        session_id: id.clone(),
        kind: kind.into(),
        data: json!({ "n": n }),
    };
    db.append_event(&ev(&a.id, "k", 1), 1).unwrap();
    db.append_event(&ev(&b.id, "k", 2), 2).unwrap();
    db.append_event(&ev(&a.id, "other", 3), 3).unwrap();
    db.append_event(&ev(&a.id, "k", 4), 4).unwrap();
    db.append_event(&ev(&c.id, "other", 5), 5).unwrap();
    let all = db.latest_event_data_all("k").unwrap();
    assert_eq!(all.len(), 2);
    for s in [&a, &b, &c] {
        assert_eq!(
            all.get(&s.id),
            db.latest_event(&s.id, "k")
                .unwrap()
                .map(|e| e.data)
                .as_ref()
        );
    }
    assert_eq!(all.get(&a.id), Some(&json!({ "n": 4 })));
}

/// PLAN 6.3: start-up recovery reads the live statuses only, and the same rows the full
/// list would give it.
#[test]
fn live_status_sessions_matches_the_full_list() {
    use SessionStatus::*;
    let db = Db::open_in_memory().unwrap();
    for (i, st) in [Queued, Spawning, Running, Failed, Terminated, Exited]
        .into_iter()
        .cycle()
        .take(30)
        .enumerate()
    {
        let mut r = sess(None);
        r.status = st;
        r.created_at = i as i64;
        db.insert_session(&r).unwrap();
        if i % 7 == 0 {
            db.archive(&r.id, 99).unwrap();
        }
    }
    let want: Vec<_> = db
        .list_sessions(SessionFilter::default())
        .unwrap()
        .into_iter()
        .filter(|r| matches!(r.status, Queued | Spawning | Running))
        .collect();
    assert!(!want.is_empty());
    assert_eq!(db.live_status_sessions().unwrap(), want);
}
