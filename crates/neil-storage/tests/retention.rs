use neil_core::{Light, NewEvent, SessionId};
use neil_storage::*;

fn sess(i: usize, archived: bool) -> SessionRow {
    SessionRow {
        id: format!("r{i:05}").parse().unwrap(),
        parent_id: None,
        env_id: "default".into(),
        repo: None,
        title: "t".into(),
        status: if archived {
            SessionStatus::Archived
        } else {
            SessionStatus::Running
        },
        state: "unknown".into(),
        light: Light::Unknown,
        pid: None,
        cloud_session_id: None,
        prompt_sha: "x".into(),
        created_at: 1,
        updated_at: 1,
        archived_at: archived.then_some(2),
        profile: "default".into(),
        location: "cloud".into(),
        work_dir: None,
        agent: "claude".into(),
    }
}
fn ev(id: &SessionId, kind: &str, n: i64) -> NewEvent {
    NewEvent {
        session_id: id.clone(),
        kind: kind.into(),
        data: serde_json::json!({ "n": n }),
    }
}
fn count(db: &Db, id: &SessionId, kind: &str) -> i64 {
    db.with_conn(|c| {
        c.query_row(
            "SELECT COUNT(*) FROM session_events WHERE session_id=?1 AND kind=?2",
            [id.as_str(), kind],
            |r| r.get(0),
        )
        .unwrap()
    })
}
fn sum(id: &SessionId, origin: &str, at: i64) -> SessionSummaryRow {
    SessionSummaryRow {
        session_id: id.to_string(),
        text: "s".into(),
        origin: origin.into(),
        model: "m".into(),
        created_at: at,
    }
}
const LIM: RetentionLimits = RetentionLimits {
    archived_events_keep: 20,
    learnings_max: 100,
    summaries_max: 100,
};

#[test]
fn retention_never_deletes_live_or_asks() {
    let db = Db::open_in_memory().unwrap();
    let (old, live) = (sess(1, true), sess(2, false));
    db.insert_session(&old).unwrap();
    db.insert_session(&live).unwrap();
    for s in [&old, &live] {
        for i in 0..100 {
            db.append_event(&ev(&s.id, "vt.activity", i), i).unwrap();
            if i % 10 == 0 {
                db.append_event(&ev(&s.id, "vt.decision", i), i).unwrap();
            }
        }
        db.append_event(&ev(&s.id, "session.discovered", 0), 0)
            .unwrap();
    }
    let st = db.retention_pass(&LIM, 10_000).unwrap();
    assert!(st.events > 0);
    // archived: asks and non-terminal events stay; noise is cut, newest 20 of all kinds kept
    assert_eq!(count(&db, &old.id, "vt.decision"), 10);
    assert_eq!(count(&db, &old.id, "session.discovered"), 1);
    assert!(count(&db, &old.id, "vt.activity") <= 20);
    assert!(count(&db, &old.id, "vt.activity") > 0, "newest kept");
    // live: untouched
    assert_eq!(count(&db, &live.id, "vt.activity"), 100);
    assert_eq!(count(&db, &live.id, "vt.decision"), 10);
    // second pass has nothing left
    assert_eq!(db.retention_pass(&LIM, 10_000).unwrap().events, 0);
}

#[test]
fn retention_deletes_in_batches() {
    let db = Db::open_in_memory().unwrap();
    let s = sess(1, true);
    db.insert_session(&s).unwrap();
    for i in 0..500 {
        db.append_event(&ev(&s.id, "vt.activity", i), i).unwrap();
    }
    assert_eq!(db.retention_pass(&LIM, 100).unwrap().events, 100);
    assert_eq!(count(&db, &s.id, "vt.activity"), 400);
    while db.retention_pass(&LIM, 100).unwrap().events > 0 {}
    assert_eq!(count(&db, &s.id, "vt.activity"), 20);
}

#[test]
fn learnings_and_summaries_capped_oldest_first_never_undecided_or_user() {
    let db = Db::open_in_memory().unwrap();
    let a = sess(1, true);
    db.insert_session(&a).unwrap();
    let lim = RetentionLimits {
        archived_events_keep: 20,
        learnings_max: 5,
        summaries_max: 1,
    };
    for i in 0..10 {
        let status = if i < 2 { "proposed" } else { "accepted" };
        db.add_learning(None, None, "k", &format!("l{i}"), status, "ai", i)
            .unwrap();
    }
    let st = db.retention_pass(&lim, 1000).unwrap();
    assert_eq!(st.learnings, 3, "8 decided, 5 allowed");
    let left = db.list_learnings(None).unwrap();
    assert_eq!(left.len(), 7);
    assert_eq!(left.iter().filter(|l| l.status == "proposed").count(), 2);
    assert!(
        left.iter().all(|l| l.text != "l2"),
        "oldest decided went first"
    );
    // summaries of archived sessions: ai ones capped, user ones kept
    let b = sess(2, true);
    db.insert_session(&b).unwrap();
    db.put_session_summary(&sum(&a.id, "proposed", 1)).unwrap();
    db.put_session_summary(&sum(&b.id, "user", 2)).unwrap();
    let c = sess(3, true);
    db.insert_session(&c).unwrap();
    db.put_session_summary(&sum(&c.id, "proposed", 3)).unwrap();
    assert_eq!(db.retention_pass(&lim, 1000).unwrap().summaries, 1);
    assert!(db.session_summary(b.id.as_str()).unwrap().is_some());
    assert!(
        db.session_summary(a.id.as_str()).unwrap().is_none(),
        "oldest ai summary"
    );
    assert!(db.session_summary(c.id.as_str()).unwrap().is_some());
}

/// 30 days of a busy archive stays bounded: 400 archived sessions x 5000 noise events a
/// day would be 60 M rows; with retention the table holds `keep` per session.
#[test]
fn db_size_after_30_days_within_budget() {
    let db = Db::open_in_memory().unwrap();
    let lim = RetentionLimits {
        archived_events_keep: 200,
        ..LIM
    };
    let mut total = 0usize;
    for day in 0..30 {
        let s = sess(day, true);
        db.insert_session(&s).unwrap();
        db.with_conn(|c| c.execute_batch("BEGIN").unwrap());
        for i in 0..1000 {
            db.append_event(&ev(&s.id, "vt.activity", i), i).unwrap();
        }
        db.with_conn(|c| c.execute_batch("COMMIT").unwrap());
        total += 1000;
        // one pass a day, small batches
        while db.retention_pass(&lim, 500).unwrap().events > 0 {}
    }
    let rows: i64 = db.with_conn(|c| {
        c.query_row("SELECT COUNT(*) FROM session_events", [], |r| r.get(0))
            .unwrap()
    });
    assert_eq!(rows, 30 * 200);
    assert!(rows < total as i64 / 4);
}

#[test]
fn prune_kind_keeps_the_newest_of_one_kind_only() {
    let db = Db::open_in_memory().unwrap();
    let (a, b) = (sess(1, false), sess(2, false));
    db.insert_session(&a).unwrap();
    db.insert_session(&b).unwrap();
    for i in 0..30 {
        db.append_event(&ev(&a.id, "ext.state", i), i).unwrap();
        db.append_event(&ev(&a.id, "sub.failed", i), i).unwrap();
        db.append_event(&ev(&b.id, "ext.state", i), i).unwrap();
    }
    assert_eq!(db.prune_kind(&a.id, "ext.state", 10).unwrap(), 20);
    assert_eq!(count(&db, &a.id, "ext.state"), 10);
    assert_eq!(count(&db, &a.id, "sub.failed"), 30);
    assert_eq!(count(&db, &b.id, "ext.state"), 30);
    // the newest ten stay
    let evs = db.events_since(&a.id, 0).unwrap();
    let n: Vec<i64> = (evs.iter().filter(|e| e.kind == "ext.state"))
        .map(|e| e.data["n"].as_i64().unwrap())
        .collect();
    assert_eq!(n, (20..30).collect::<Vec<_>>());
    assert_eq!(db.prune_kind(&a.id, "ext.state", 10).unwrap(), 0);
}
