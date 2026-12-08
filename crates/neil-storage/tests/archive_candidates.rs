use neil_core::{Light, NewEvent};
use neil_storage::*;
use rusqlite::trace::{TraceEvent, TraceEventCodes};
use std::sync::atomic::{AtomicUsize, Ordering};

static STMTS: AtomicUsize = AtomicUsize::new(0);

fn row(i: usize, parent: Option<usize>, status: SessionStatus, light: Light) -> SessionRow {
    SessionRow {
        id: format!("c{i:05}").parse().unwrap(),
        parent_id: parent.map(|p| format!("c{p:05}").parse().unwrap()),
        env_id: "default".into(),
        repo: None,
        title: "t".into(),
        status,
        state: "unknown".into(),
        light,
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
fn archive_candidates_is_one_statement_for_any_number_of_children() {
    let db = Db::open_in_memory().unwrap();
    db.insert_session(&row(0, None, SessionStatus::Running, Light::Green))
        .unwrap();
    for i in 1..=300 {
        let st = if i % 3 == 0 {
            SessionStatus::Running
        } else {
            SessionStatus::Exited
        };
        let light = if i % 5 == 0 { Light::Red } else { Light::Green };
        db.insert_session(&row(i, Some(0), st, light)).unwrap();
        if st == SessionStatus::Exited {
            db.append_event(
                &NewEvent {
                    session_id: format!("c{i:05}").parse().unwrap(),
                    kind: "session.exited".into(),
                    data: serde_json::json!({}),
                },
                1000 + i as i64,
            )
            .unwrap();
        }
    }
    db.append_event(
        &NewEvent {
            session_id: "c00001".parse().unwrap(),
            kind: "session.unarchived".into(),
            data: serde_json::json!({}),
        },
        5,
    )
    .unwrap();
    db.with_conn_mut(|c| {
        c.trace_v2(
            TraceEventCodes::SQLITE_TRACE_STMT,
            Some(|e: TraceEvent<'_>| {
                if matches!(e, TraceEvent::Stmt(..)) {
                    STMTS.fetch_add(1, Ordering::SeqCst);
                }
            }),
        )
        .unwrap();
    });
    STMTS.store(0, Ordering::SeqCst);
    let c = db.archive_candidates().unwrap();
    assert_eq!(
        STMTS.load(Ordering::SeqCst),
        1,
        "one statement, not two per child"
    );
    // exited, not red, parent exists: 200 exited minus the red ones (multiples of 5, not of 3)
    let want = (1..=300).filter(|i| i % 3 != 0 && i % 5 != 0).count();
    assert_eq!(c.len(), want);
    let first = c.iter().find(|x| x.row.id.as_str() == "c00001").unwrap();
    assert!(first.unarchived);
    assert_eq!(first.exited_at, Some(1001));
    assert!(
        !c.iter()
            .find(|x| x.row.id.as_str() == "c00002")
            .unwrap()
            .unarchived
    );
}
