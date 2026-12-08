//! A notification daemon that never answers must not stall any caller (blocking audit B3).
use neil_bridge::*;
use neil_core::{Light, SessionId, config::NotifyCfg};
use neil_runner::Redactor;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// A backend whose `show` never returns until the test ends (a hung D-Bus daemon).
struct Hung {
    calls: Mutex<usize>,
    release: Mutex<Option<mpsc::Receiver<()>>>,
}
impl Hung {
    fn new() -> (Arc<Self>, mpsc::Sender<()>) {
        let (tx, rx) = mpsc::channel();
        (
            Arc::new(Self {
                calls: Mutex::new(0),
                release: Mutex::new(Some(rx)),
            }),
            tx,
        )
    }
}
impl ToastBackend for Hung {
    fn show(&self, _: &Toast, _: Box<dyn FnOnce() + Send>) -> Result<(), BridgeError> {
        *self.calls.lock().unwrap() += 1;
        let rx = self.release.lock().unwrap().take();
        if let Some(rx) = rx {
            let _ = rx.recv(); // hangs until the test releases it
        }
        Ok(())
    }
}

fn test_req() -> NotifyRequest {
    NotifyRequest::new(NotifyKind::Test, "t", "b")
}

#[test]
fn send_gives_up_after_the_timeout_and_then_fails_fast() {
    let (b, release) = Hung::new();
    let n = Notifier::new(NotifyCfg::default(), Redactor::default(), b.clone())
        .with_timeout(Duration::from_millis(200));
    let t = Instant::now();
    assert!(n.send(&test_req()).is_err(), "a hung daemon is an error");
    let first = t.elapsed();
    assert!(first < Duration::from_secs(2), "bounded: {first:?}");
    // While the daemon is stuck, later notifications fail at once.
    let t = Instant::now();
    for _ in 0..50 {
        assert!(n.send(&test_req()).is_err());
    }
    assert!(
        t.elapsed() < Duration::from_millis(200),
        "{:?}",
        t.elapsed()
    );
    // Once it answers, notifications work again.
    release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while n.send(&test_req()).is_err() {
        assert!(Instant::now() < deadline, "recovered");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(*b.calls.lock().unwrap() >= 2);
}

#[tokio::test(flavor = "current_thread")]
async fn os_bridge_notify_never_waits_for_the_daemon() {
    let (b, _release) = Hung::new();
    let n = Arc::new(Notifier::new(NotifyCfg::default(), Redactor::default(), b));
    let bridge = OsNotifyBridge::with_notifier(n);
    let m = Outbound {
        session_id: SessionId::new(),
        title: "t".into(),
        text: "needs_you: waiting".into(),
        light: Light::Red,
        thread: None,
        detail: None,
        repo: None,
        muted: false,
    };
    let t = Instant::now();
    let mut dropped = 0;
    for _ in 0..200 {
        if bridge.notify(&m).await.is_err() {
            dropped += 1;
        }
    }
    let took = t.elapsed();
    assert!(took < Duration::from_millis(500), "notify waited: {took:?}");
    assert!(dropped > 0, "a full queue drops instead of waiting");
}
