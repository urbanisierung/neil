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
    assert_eq!(migrate(&mut c).unwrap(), 1);
    assert_eq!(migrate(&mut c).unwrap(), 1);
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
