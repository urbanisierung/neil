use neil_core::{Light, NewEvent, SessionId};
use neil_storage::*;
use serde_json::json;
use std::{process::Command, thread, time::Duration};

fn sess() -> SessionRow {
    SessionRow {
        id: SessionId::new(),
        parent_id: None,
        env_id: "default".into(),
        repo: None,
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
fn ne(id: &SessionId, kind: &str, n: i64) -> NewEvent {
    NewEvent {
        session_id: id.clone(),
        kind: kind.into(),
        data: json!({"n": n}),
    }
}

/// Improve 11.3: the batched read of the board is the per-session read, for every id at
/// once (more ids than one statement holds, sessions with fewer events than `n`, none).
#[test]
fn last_events_many_is_last_events_of_each() {
    let db = Db::open_in_memory().unwrap();
    let mut ids = vec![];
    for _ in 0..230 {
        let s = sess();
        db.insert_session(&s).unwrap();
        ids.push(s.id);
    }
    // Interleaved writes: the ids of one session are not contiguous.
    for i in 0..7i64 {
        for (k, id) in ids.iter().enumerate() {
            if i < k as i64 % 7 {
                db.append_event(&ne(id, "a", i), i).unwrap();
            }
        }
    }
    ids.push(SessionId::new());
    for n in [1, 3, 40] {
        let many = db.last_events_many(&ids, n).unwrap();
        for id in &ids {
            let one = db.last_events(id, n).unwrap();
            let got = many.get(id).cloned().unwrap_or_default();
            assert_eq!(
                got.iter().map(|e| e.id).collect::<Vec<_>>(),
                one.iter().map(|e| e.id).collect::<Vec<_>>()
            );
        }
    }
    assert!(db.last_events_many(&ids, 0).unwrap().is_empty());
    assert!(db.last_events_many(&[], 5).unwrap().is_empty());
}

#[test]
fn last_events_and_kind() {
    let db = Db::open_in_memory().unwrap();
    let s = sess();
    db.insert_session(&s).unwrap();
    for i in 0..10 {
        db.append_event(&ne(&s.id, if i % 3 == 0 { "a" } else { "b" }, i), i)
            .unwrap();
    }
    let l = db.last_events(&s.id, 3).unwrap();
    assert_eq!(
        l.iter()
            .map(|e| e.data["n"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        [7, 8, 9]
    );
    assert!(db.last_events(&s.id, 0).unwrap().is_empty());
    assert_eq!(db.last_event_of_kind("a").unwrap().unwrap().data["n"], 9);
    assert_eq!(db.last_event_of_kind("b").unwrap().unwrap().data["n"], 8);
    assert!(db.last_event_of_kind("zz").unwrap().is_none());
    let plan: String = db.with_conn(|c| {
        c.query_row(
            "EXPLAIN QUERY PLAN SELECT id FROM session_events WHERE kind='a' ORDER BY id DESC LIMIT 1",
            [],
            |r| r.get(3),
        )
        .unwrap()
    });
    assert!(plan.contains("session_events_kind_id"), "{plan}");
}

#[test]
fn limits_roundtrip() {
    let db = Db::open_in_memory().unwrap();
    let l = |w: &str, p: f64| LimitRow {
        profile: "p".into(),
        window: w.into(),
        used_pct: Some(p),
        status: "allowed".into(),
        resets_at: Some(100),
        source: "get_usage".into(),
        seen_at: 5,
        raw: r#"{"x":1}"#.into(),
    };
    db.put_limit(&l("five_hour", 10.0)).unwrap();
    db.put_limit(&l("five_hour", 20.0)).unwrap();
    db.put_limit(&l("seven_day", 30.0)).unwrap();
    let v = db.limits(Some("p")).unwrap();
    assert_eq!(v.len(), 2);
    assert_eq!(v[0].used_pct, Some(20.0));
    assert!(db.limits(Some("q")).unwrap().is_empty());
    db.replace_limits("p", &[l("seven_day", 1.0)]).unwrap();
    assert_eq!(db.limits(None).unwrap().len(), 1);
    assert_eq!(db.clear_limits("p").unwrap(), 1);
    let s = LimitSnapshot {
        profile: "p".into(),
        source: "get_usage".into(),
        seen_at: 1,
        raw: "{}".into(),
    };
    db.put_limit_snapshot(&s).unwrap();
    db.put_limit_snapshot(&LimitSnapshot {
        raw: r#"{"a":2}"#.into(),
        ..s.clone()
    })
    .unwrap();
    assert_eq!(
        db.limit_snapshot("p", "get_usage").unwrap().unwrap().raw,
        r#"{"a":2}"#
    );
    assert!(db.limit_snapshot("p", "nope").unwrap().is_none());
}

#[test]
fn usage_hour_roundtrip() {
    let db = Db::open_in_memory().unwrap();
    let r = |h: i64, n: u64| UsageHourRow {
        profile: "p".into(),
        hour: h * 3600,
        model: "m".into(),
        input: n,
        output: 1,
        cache_read: 0,
        cache_write_5m: 0,
        cache_write_1h: 0,
        messages: 1,
    };
    db.add_usage_hour(&r(1, 5)).unwrap();
    db.add_usage_hour(&r(1, 7)).unwrap();
    db.add_usage_hour(&r(2, 1)).unwrap();
    let v = db.usage_hours(Some("p"), 0, 10 * 3600).unwrap();
    assert_eq!((v.len(), v[0].input, v[0].messages), (2, 12, 2));
    db.replace_usage_hours("p", 0, 2 * 3600, &[r(1, 99)])
        .unwrap();
    let v = db.usage_hours(None, 0, 10 * 3600).unwrap();
    assert_eq!((v[0].input, v[1].hour), (99, 2 * 3600));
    assert_eq!(db.prune_usage_hours(2 * 3600).unwrap(), 1);
}

#[test]
fn reads_do_not_wait_behind_a_writer() {
    let d = tempfile::tempdir().unwrap();
    let db = Db::open(&d.path().join("n.db")).unwrap();
    let s = sess();
    db.insert_session(&s).unwrap();
    // Another connection holds the write lock for 3 s (longer than any read may take).
    let p = d.path().join("n.db");
    let h = thread::spawn(move || {
        let c = rusqlite::Connection::open(p).unwrap();
        c.execute_batch("BEGIN IMMEDIATE").unwrap();
        thread::sleep(Duration::from_millis(1500));
        c.execute_batch("COMMIT").unwrap();
    });
    thread::sleep(Duration::from_millis(200));
    let t = std::time::Instant::now();
    assert_eq!(db.list_sessions(SessionFilter::default()).unwrap().len(), 1);
    assert!(db.last_events(&s.id, 5).unwrap().is_empty());
    assert!(
        t.elapsed() < Duration::from_millis(500),
        "{:?}",
        t.elapsed()
    );
    h.join().unwrap();
}

#[test]
fn backup_under_write_load() {
    let d = tempfile::tempdir().unwrap();
    let db = Db::open(&d.path().join("n.db")).unwrap();
    let s = sess();
    db.insert_session(&s).unwrap();
    for i in 0..200 {
        db.append_event(&ne(&s.id, "k", i), i).unwrap();
    }
    let w = db.clone();
    let id = s.id.clone();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let st = stop.clone();
    let h = thread::spawn(move || {
        let mut i = 1000;
        while !st.load(std::sync::atomic::Ordering::Relaxed) {
            w.append_event(&ne(&id, "k", i), i).unwrap();
            i += 1;
        }
    });
    let dest = d.path().join("b.db");
    db.backup_to(&dest).unwrap();
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    h.join().unwrap();
    verify(&dest).unwrap();
}

/// Several Neil processes (one per profile) on one data dir: separate connections write
/// and read at once; nobody gets "locked", all rows land, and migration races are safe.
#[test]
fn two_processes_one_db() {
    if let Ok(p) = std::env::var("NEIL_TEST_CHILD_DB") {
        let db = Db::open(std::path::Path::new(&p)).unwrap();
        let s = sess();
        db.insert_session(&s).unwrap();
        for i in 0..300 {
            db.append_event(&ne(&s.id, "child", i), i).unwrap();
            let _ = db.list_sessions(SessionFilter::default()).unwrap();
        }
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("n.db");
    let exe = std::env::current_exe().unwrap();
    let kids: Vec<_> = (0..2)
        .map(|_| {
            Command::new(&exe)
                .args(["two_processes_one_db", "--exact", "--nocapture"])
                .env("NEIL_TEST_CHILD_DB", &p)
                .spawn()
                .unwrap()
        })
        .collect();
    let db = Db::open(&p).unwrap(); // opens (and migrates) concurrently with the children
    let s = sess();
    db.insert_session(&s).unwrap();
    for i in 0..300 {
        db.append_event(&ne(&s.id, "parent", i), i).unwrap();
        let _ = db.list_sessions(SessionFilter::default()).unwrap();
    }
    for mut k in kids {
        assert!(k.wait().unwrap().success());
    }
    assert_eq!(db.list_sessions(SessionFilter::default()).unwrap().len(), 3);
    assert_eq!(db.last_events(&s.id, 1000).unwrap().len(), 300);
    let n: i64 = db.with_conn(|c| {
        c.query_row("SELECT COUNT(*) FROM session_events", [], |r| r.get(0))
            .unwrap()
    });
    assert_eq!(n, 900);
}

#[test]
fn session_hours_rebuild_profile_sums_and_keep_spend_rows() {
    let db = Db::open_in_memory().unwrap();
    let r = |model: &str, hour: i64, input: u64| UsageHourRow {
        profile: "p".into(),
        hour: hour * 3600,
        model: model.into(),
        input,
        output: 0,
        cache_read: 0,
        cache_write_5m: 0,
        cache_write_1h: 0,
        messages: 1,
    };
    db.add_usage_hour(&r("spend:USD", 1, 700)).unwrap();
    db.replace_session_hours("a", "p", &[r("m", 1, 5)]).unwrap();
    db.replace_session_hours("b", "p", &[r("m", 1, 7), r("m", 2, 1)])
        .unwrap();
    // A re-read of "a" replaces its rows; nothing is counted twice.
    db.replace_session_hours("a", "p", &[r("m", 1, 6)]).unwrap();
    let v = db.usage_hours(Some("p"), 0, 10 * 3600).unwrap();
    let tok: u64 = v.iter().filter(|h| h.model == "m").map(|h| h.input).sum();
    assert_eq!(tok, 14);
    assert_eq!(v.iter().filter(|h| h.model == "spend:USD").count(), 1);
}

#[test]
fn session_token_hours_sum_per_hour_without_cache_reads() {
    let db = Db::open_in_memory().unwrap();
    let r = |model: &str, hour: i64, input: u64| UsageHourRow {
        profile: "p".into(),
        hour: hour * 3600,
        model: model.into(),
        input,
        output: 2,
        cache_read: 1000,
        cache_write_5m: 3,
        cache_write_1h: 4,
        messages: 1,
    };
    db.replace_session_hours(
        "a",
        "p",
        &[r("m", 1, 5), r("n", 1, 6), r("m", 3, 1), r("m", 9, 1)],
    )
    .unwrap();
    db.replace_session_hours("b", "p", &[r("m", 1, 100)])
        .unwrap();
    let v = db.session_token_hours("a", 0, 5 * 3600).unwrap();
    assert_eq!(
        v,
        vec![(3600, (5 + 2 + 3 + 4) + (6 + 2 + 3 + 4)), (3 * 3600, 1 + 9)]
    );
    assert!(
        db.session_token_hours("zz", 0, 10 * 3600)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn session_lookups_use_indexes() {
    let db = Db::open_in_memory().unwrap();
    for (q, idx) in [
        (
            "SELECT id FROM sessions WHERE cloud_session_id IN ('a','b') ORDER BY created_at, id LIMIT 1",
            "sessions_cloud_sid",
        ),
        (
            "SELECT id FROM sessions WHERE prompt_sha='branch:x' AND prompt_sha LIKE 'branch:%' ORDER BY created_at, id LIMIT 1",
            "sessions_prompt_sha",
        ),
    ] {
        let plan: String = db.with_conn(|c| {
            let mut st = c.prepare(&format!("EXPLAIN QUERY PLAN {q}")).unwrap();
            st.query_map([], |r| r.get::<_, String>(3))
                .unwrap()
                .map(|x| x.unwrap())
                .collect::<Vec<_>>()
                .join(";")
        });
        assert!(plan.contains(idx), "{q}: {plan}");
    }
}
