mod common;
use common::*;
use neil_orchestrator::queue::admit;
use neil_storage::{SessionFilter, SessionStatus::*};

#[test]
fn admit_math() {
    assert_eq!(admit(0, 2), 2);
    assert_eq!(admit(2, 2), 0);
    assert_eq!(admit(3, 2), 0);
    assert_eq!(admit(1, 2), 1);
}

#[tokio::test]
async fn max_two_running_rest_fifo() {
    let mut c = cfg();
    c.global.max_concurrent_sessions = 2;
    let h = harness(c, vec![b"hi".to_vec()]);
    let mut ids = vec![];
    for i in 0..5 {
        ids.push(h.o.spawn(req(&format!("t{i}"))).await.unwrap());
    }
    let st = |h: &H| -> Vec<_> {
        ids.iter()
            .map(|i| h.db.get_session(i).unwrap().status)
            .collect()
    };
    assert_eq!(st(&h), [Running, Running, Queued, Queued, Queued]);
    h.fake.exit(&ids[1], 0).unwrap();
    h.o.tick().await;
    assert_eq!(st(&h), [Running, Exited, Running, Queued, Queued]);
    h.fake.exit(&ids[0], 0).unwrap();
    h.o.tick().await;
    assert_eq!(st(&h), [Exited, Exited, Running, Running, Queued]);
    assert_eq!(
        h.db.list_sessions(SessionFilter::default()).unwrap().len(),
        5
    );
}

#[tokio::test]
async fn terminate_queued_never_starts() {
    let mut c = cfg();
    c.global.max_concurrent_sessions = 1;
    let h = harness(c, vec![]);
    let a = h.o.spawn(req("a")).await.unwrap();
    let b = h.o.spawn(req("b")).await.unwrap();
    h.o.terminate(&b).await.unwrap();
    h.fake.exit(&a, 0).unwrap();
    h.o.tick().await;
    assert_eq!(h.db.get_session(&b).unwrap().status, Terminated);
    assert_eq!(h.fake.spawned().len(), 1);
}
