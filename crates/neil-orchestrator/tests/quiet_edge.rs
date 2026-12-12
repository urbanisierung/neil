//! Quiet-edge probe (improve PLAN 2.2): a session's screen is read ~200 ms after its output
//! goes quiet, not at the next 5 s tick. Second ask (2.4): a new, different question while
//! the session already waits notifies again, once, without the question's text.
mod common;
use common::*;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

async fn wait_for(what: &str, ms: u64, mut f: impl FnMut() -> bool) -> Duration {
    let t = Instant::now();
    while !f() {
        assert!(
            t.elapsed() < Duration::from_millis(ms),
            "timed out after {ms} ms waiting for {what}"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    t.elapsed()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn quiet_edge_probe_notifies_before_the_tick() {
    let h = harness(cfg(), vec![b"working".to_vec()]);
    assert!(
        h.o.cfg().thresholds.poll_secs >= 5,
        "the tick is the slow path"
    );
    let stop = CancellationToken::new();
    let run = tokio::spawn(h.o.clone().run(stop.clone()));
    let id = h.o.spawn(req("demo")).await.unwrap();
    wait_for("the first read", 8000, || {
        h.db.get_session(&id).is_ok_and(|r| r.state == "working")
    })
    .await;
    // Just after a tick: the next one is ~5 s away.
    tokio::time::sleep(Duration::from_millis(700)).await;
    h.fake
        .push_output(&id, b"\r\x1b[2KDo you want to proceed? (y/n)")
        .unwrap();
    let took = wait_for("notify.sent", 1500, || !h.os.sent().is_empty()).await;
    eprintln!("last byte -> notify.sent: {took:?}");
    assert_eq!(h.db.get_session(&id).unwrap().state, "needs_me");
    stop.cancel();
    let _ = run.await;
}

#[tokio::test]
async fn second_ask_notifies_once() {
    let h = harness(cfg(), vec![b"Do you want to proceed? (y/n)".to_vec()]);
    let id = h.o.spawn(req("demo")).await.unwrap();
    h.o.tick().await;
    assert_eq!(h.db.get_session(&id).unwrap().state, "needs_me");
    assert_eq!((h.os.sent().len(), h.bridge.sent().len()), (1, 1));
    // I10: the first ask's toast is title-only too.
    for m in [&h.os.sent()[0], &h.bridge.sent()[0]] {
        assert!(!format!("{m:?}").contains("proceed"), "{m:?}");
    }
    // The same prompt redrawn: not a new ask.
    h.fake
        .push_output(&id, b"\r\x1b[2KDo you want to proceed? (y/n)")
        .unwrap();
    h.o.tick().await;
    assert_eq!((h.os.sent().len(), h.bridge.sent().len()), (1, 1));
    // A different question replaces it while the session still waits.
    h.fake
        .push_output(&id, b"\r\x1b[2KDelete the demo branch s3cret-plan? (y/n)")
        .unwrap();
    h.o.tick().await;
    assert_eq!(h.db.get_session(&id).unwrap().state, "needs_me");
    assert_eq!(
        (h.os.sent().len(), h.bridge.sent().len()),
        (2, 2),
        "the second ask notifies"
    );
    h.o.tick().await;
    h.o.tick().await;
    assert_eq!((h.os.sent().len(), h.bridge.sent().len()), (2, 2), "once");
    // The toast of a second ask names the session only, never the question.
    for m in [&h.os.sent()[1], &h.bridge.sent()[1]] {
        assert!(!format!("{} {}", m.title, m.text).contains("s3cret-plan"));
    }
    let sent =
        h.db.events_since(&id, 0)
            .unwrap()
            .into_iter()
            .filter(|e| e.kind == "notify.sent")
            .count();
    assert_eq!(sent, 4, "two bridges, two asks");
}

/// The stored mute mark of a session travels with its notification (improve PLAN 2.5):
/// the desktop notifier drops it (`neil_bridge` notify tests).
#[tokio::test]
async fn muted_session_is_flagged_to_the_bridges() {
    use neil_board::Surface;
    use neil_orchestrator::OverlayEdit;
    let h = harness(cfg(), vec![b"Do you want to proceed? (y/n)".to_vec()]);
    let quiet = h.o.spawn(req("demo")).await.unwrap();
    let loud = h.o.spawn(req("demo two")).await.unwrap();
    h.o.set_overlay(&quiet, OverlayEdit::Mute(true), Surface::Local)
        .await
        .unwrap();
    h.o.tick().await;
    let sent = h.os.sent();
    assert_eq!(sent.len(), 2);
    for m in sent {
        assert_eq!(m.muted, m.session_id == quiet);
        assert_ne!(m.session_id == loud, m.muted);
    }
}

/// I10, stage-spec §16: a stuck item is announced like an ask: the session title and the
/// rule and state word, on every bridge, nothing the screen showed.
#[tokio::test]
async fn stuck_item_toast_is_title_only() {
    let mut c = cfg();
    c.attention.push(neil_core::config::Attention {
        name: "stuck".into(),
        when: r#"session.state == "stalled""#.into(),
        priority: 10,
        notify: vec!["slack".into(), "os".into()],
    });
    let h = harness(c, vec![b"deleting s3cret-plan".to_vec()]);
    let id = h.o.spawn(req("demo")).await.unwrap();
    h.o.tick().await;
    h.clock.advance(900);
    h.o.tick().await;
    assert_eq!(h.db.get_session(&id).unwrap().state, "stalled");
    for sent in [h.os.sent(), h.bridge.sent()] {
        let m = sent
            .iter()
            .find(|m| m.text.starts_with("stuck"))
            .expect("the stuck toast");
        assert!(!format!("{m:?}").contains("s3cret-plan"), "{m:?}");
    }
}
