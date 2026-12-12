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

#[tokio::test]
async fn gate_wait_keeps_work_queued_and_a_later_tick_starts_it() {
    use neil_orchestrator::queue::QueueGate;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    let h = harness(cfg(), vec![]);
    let open = Arc::new(AtomicBool::new(false));
    let o2 = open.clone();
    h.o.set_queue_gate(Arc::new(move |_cfg, _profile, _now| {
        if o2.load(SeqCst) {
            QueueGate::Go
        } else {
            QueueGate::Wait {
                until: Some(i64::MAX),
                why: "5h limit reached".into(),
            }
        }
    }));
    let a = h.o.spawn(req("a")).await.unwrap(); // returns at once: Wait never blocks
    assert_eq!(h.db.get_session(&a).unwrap().status, Queued);
    assert!(h.fake.spawned().is_empty());
    h.o.tick().await; // still waiting: re-checked, not started
    assert_eq!(h.db.get_session(&a).unwrap().status, Queued);
    // A queued session can still be ended while it waits.
    let b = h.o.spawn(req("b")).await.unwrap();
    h.o.terminate(&b).await.unwrap();
    assert_eq!(h.db.get_session(&b).unwrap().status, Terminated);
    open.store(true, SeqCst);
    h.o.tick().await;
    assert_eq!(h.db.get_session(&a).unwrap().status, Running);
}

#[tokio::test]
async fn no_start_inside_exhausted_window() {
    use neil_core::limits::{Window, WindowKind, spent_until};
    use neil_orchestrator::queue::QueueGate;
    use std::sync::Arc;
    let h = harness(cfg(), vec![]);
    let now = neil_orchestrator::Clock::now(&*h.clock);
    let reset = now + 3600;
    let w = Window {
        kind: WindowKind::FiveHour,
        used_pct: Some(100.0),
        resets_at: Some(reset),
    };
    h.o.set_queue_gate(Arc::new(move |_c, _p, now| {
        match spent_until(&w, &[], now) {
            Some(until) => QueueGate::Wait {
                until: Some(until),
                why: "5h limit reached".into(),
            },
            None => QueueGate::Go,
        }
    }));
    let a = h.o.spawn(req("a")).await.unwrap();
    assert_eq!(h.db.get_session(&a).unwrap().status, Queued);
    // `until` is persisted for the profile
    let key = "queue.hold.default".to_string();
    assert_eq!(h.db.ui_kv_get(&key).unwrap(), Some(reset.to_string()));
    h.clock.advance(3601);
    h.o.tick().await;
    assert_eq!(h.db.get_session(&a).unwrap().status, Running);
    assert_eq!(h.db.ui_kv_get(&key).unwrap(), Some(String::new()));
}

/// S1: the forecast holds only starts nobody typed. A start by hand goes at once; a workflow
/// start waits (`queued`) and starts when the forecast clears (virtual clock, no sleep).
#[tokio::test]
async fn the_forecast_holds_unattended_starts_only_and_lets_go_when_it_clears() {
    use neil_orchestrator::queue::{QueueGate, WHY_FORECAST};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    let h = harness(cfg(), vec![]);
    let held = Arc::new(AtomicBool::new(true));
    let h2 = held.clone();
    h.o.set_queue_gate(Arc::new(move |_c, _p, _now| {
        if h2.load(SeqCst) {
            QueueGate::Wait {
                until: Some(i64::MAX),
                why: WHY_FORECAST.into(),
            }
        } else {
            QueueGate::Go
        }
    }));
    let mut r = req("by hand");
    let hand = h.o.spawn(r.clone()).await.unwrap();
    assert_eq!(
        h.db.get_session(&hand).unwrap().status,
        Running,
        "never held"
    );
    r.task = "nightly".into();
    r.unattended = true;
    let wf = h.o.spawn(r).await.unwrap();
    assert_eq!(h.db.get_session(&wf).unwrap().status, Queued);
    h.o.tick().await;
    assert_eq!(h.db.get_session(&wf).unwrap().status, Queued, "still held");
    held.store(false, SeqCst);
    h.clock.advance(60);
    h.o.tick().await;
    assert_eq!(
        h.db.get_session(&wf).unwrap().status,
        Running,
        "the forecast cleared"
    );
}

/// A reached limit holds every start, by hand or not (as before).
#[tokio::test]
async fn a_reached_limit_still_holds_a_start_by_hand() {
    use neil_orchestrator::queue::QueueGate;
    use std::sync::Arc;
    let h = harness(cfg(), vec![]);
    h.o.set_queue_gate(Arc::new(|_c, _p, _now| QueueGate::Wait {
        until: Some(i64::MAX),
        why: "5h limit reached".into(),
    }));
    let a = h.o.spawn(req("a")).await.unwrap();
    assert_eq!(h.db.get_session(&a).unwrap().status, Queued);
}
