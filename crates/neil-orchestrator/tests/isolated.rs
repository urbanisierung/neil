//! Improve 8.4: the orchestrator's loops run on their own thread and runtime, so a write
//! that waits for another process's lock never stalls the caller's async work.
mod common;
use common::{CEIL, cfg, req};
use neil_backend::FakeBackend;
use neil_board::Gate;
use neil_core::EventBus;
use neil_orchestrator::{Deps, Orchestrator, SystemClock};
use neil_rules::Rules;
use neil_runner::Redactor;
use neil_storage::Db;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

#[tokio::test(flavor = "current_thread")]
async fn a_write_waiting_for_the_lock_does_not_stall_the_callers_runtime() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("n.db");
    let db = Db::open(&path).unwrap();
    db.with_conn(|c| c.busy_timeout(Duration::from_millis(400)).unwrap());
    let cfg = cfg();
    let fake = FakeBackend::new(vec![b"working".to_vec()]);
    let o = Orchestrator::new(Deps {
        profile: neil_core::config::active_profile_name(&cfg, None, None).unwrap(),
        gate: Gate::from_config(&cfg, &CEIL).unwrap(),
        rules: Arc::new(Rules::compile(&cfg).unwrap()),
        cfg: Arc::new(cfg),
        db: db.clone(),
        bus: EventBus::new(64),
        backend: Arc::new(fake.clone()),
        bridges: vec![],
        clock: Arc::new(SystemClock),
        redactor: Arc::new(Redactor::default()),
    });
    let stop = CancellationToken::new();
    let done = o.clone().run_isolated(stop.clone()).unwrap();
    let id = o.spawn(req("demo")).await.unwrap();
    let end = Instant::now() + Duration::from_secs(20);
    while !db.get_session(&id).is_ok_and(|r| r.state == "working") {
        assert!(Instant::now() < end, "first read");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // Another process holds the write lock; the session asks, so the loops must write.
    let other = Db::open(&path).unwrap();
    other.with_conn(|c| c.execute_batch("BEGIN IMMEDIATE").unwrap());
    fake.push_output(&id, b"\r\x1b[2KDo you want to run the demo step? (y/n)")
        .unwrap();
    let step = Duration::from_millis(5);
    let (mut worst, end) = (Duration::ZERO, Instant::now() + Duration::from_secs(10));
    while o.storage_errors() == 0 {
        assert!(Instant::now() < end, "the write never met the lock");
        let t = Instant::now();
        tokio::time::sleep(step).await;
        worst = worst.max(t.elapsed().saturating_sub(step));
    }
    other.with_conn(|c| c.execute_batch("ROLLBACK").unwrap());
    stop.cancel();
    let _ = done.await;
    assert!(
        worst < Duration::from_millis(150),
        "this runtime stalled {worst:?} behind the orchestrator's write"
    );
}
