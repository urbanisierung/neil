//! Seeded-database helper shared by the storage benches.
#![allow(dead_code)]
use neil_core::{Light, NewEvent, SessionId};
use neil_storage::{Db, SessionRow, SessionStatus, ThreadRow};

pub const SESSIONS: usize = 2000;
pub const EVENTS_PER: usize = 50;

pub fn sid(i: usize) -> SessionId {
    format!("s{i:05}").parse().unwrap()
}

/// 2000 sessions, 50 events each (100k rows), a quarter with unread threads. On disk (WAL),
/// like the app.
pub fn seeded(dir: &std::path::Path) -> Db {
    let db = Db::open(&dir.join("bench.db")).unwrap();
    db.with_conn(|c| c.execute_batch("BEGIN").unwrap());
    for i in 0..SESSIONS {
        db.insert_session(&SessionRow {
            id: sid(i),
            parent_id: (i % 10 != 0).then(|| sid(i - i % 10)),
            env_id: "local".into(),
            repo: Some(format!("acme/repo{}", i % 20)),
            title: format!("session {i}"),
            status: SessionStatus::Running,
            state: "working".into(),
            light: Light::Green,
            pid: None,
            cloud_session_id: None,
            prompt_sha: "x".into(),
            created_at: i as i64,
            updated_at: i as i64,
            archived_at: None,
            profile: "default".into(),
            location: "cloud".into(),
            work_dir: None,
            agent: "claude".into(),
        })
        .unwrap();
        for k in 0..EVENTS_PER {
            db.append_event(
                &NewEvent {
                    session_id: sid(i),
                    kind: if k % 10 == 0 {
                        "vt.decision"
                    } else {
                        "vt.activity"
                    }
                    .into(),
                    data: serde_json::json!({"line": "building crate", "k": k}),
                },
                (i * EVENTS_PER + k) as i64,
            )
            .unwrap();
        }
        if i % 4 == 0 {
            db.upsert_thread(&ThreadRow {
                session_id: sid(i),
                bridge: "slack".into(),
                external_id: format!("t{i}"),
                unread: 3,
                updated_at: 0,
            })
            .unwrap();
        }
    }
    db.with_conn(|c| c.execute_batch("COMMIT").unwrap());
    db
}
