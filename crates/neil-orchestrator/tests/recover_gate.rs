//! PLAN 6.3: start-up recovery runs off the frame path; nothing is stored or started until
//! it is done, so it can never mark a session of this run as lost.
mod common;
use common::*;
use neil_storage::SessionStatus;
use std::time::Duration;

#[tokio::test]
async fn no_spawn_before_recover() {
    let h = harness(cfg(), vec![]);
    // a row left by a previous process
    let mut ghost = {
        let id = h.o.spawn(req("a")).await.unwrap();
        h.o.terminate(&id).await.unwrap();
        h.db.get_session(&id).unwrap()
    };
    ghost.id = "ghost".parse().unwrap();
    ghost.status = SessionStatus::Running;
    h.db.insert_session(&ghost).unwrap();
    let before = h.db.list_sessions(Default::default()).unwrap().len();

    h.o.hold_spawns_until_recovered();
    assert!(!h.o.recovered());
    let o = h.o.clone();
    let spawn = tokio::spawn(async move { o.spawn(req("new work")).await });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!spawn.is_finished(), "spawn must wait for recover");
    assert_eq!(
        h.db.list_sessions(Default::default()).unwrap().len(),
        before,
        "nothing stored before recover"
    );

    h.o.recover().await.unwrap();
    assert!(h.o.recovered());
    let id = spawn.await.unwrap().unwrap();
    assert!(h.o.is_live(&id));
    assert_eq!(
        h.db.get_session(&id).unwrap().status,
        SessionStatus::Running
    );
    assert_eq!(
        h.db.get_session(&ghost.id).unwrap().status,
        SessionStatus::Failed
    );
    // a second pass leaves this run's session alone
    h.o.recover().await.unwrap();
    assert!(h.o.is_live(&id));
    assert_eq!(
        h.db.get_session(&id).unwrap().status,
        SessionStatus::Running
    );
}

/// Without a hold (tests, CLI) nothing waits.
#[tokio::test]
async fn spawn_does_not_wait_without_a_hold() {
    let h = harness(cfg(), vec![]);
    assert!(h.o.recovered());
    h.o.spawn(req("a")).await.unwrap();
}
