//! Improve PLAN 11.4: a click on a notification names its session (the GUI shows it as a
//! deep link), and a notification shown while the window is away is counted for the
//! stage's "while you were away" digest. One test: the counters are process-wide.
use neil_bridge::*;
use neil_core::{config::NotifyCfg, ids::SessionId, notify_rt};
use neil_runner::Redactor;
use std::sync::Arc;

struct Clicks;
impl ToastBackend for Clicks {
    fn show(&self, _: &Toast, click: Box<dyn FnOnce() + Send>) -> Result<(), BridgeError> {
        click();
        Ok(())
    }
}

fn ctx(now: i64, focused: bool) -> NotifyCtx {
    NotifyCtx {
        now,
        minute_of_day: 12 * 60,
        focused,
        muted: false,
    }
}

#[test]
fn click_names_the_session_and_away_toasts_are_counted() {
    let cfg = NotifyCfg {
        only_when_unfocused: false,
        dedupe_secs: 0,
        ..Default::default()
    };
    let n = Notifier::new(cfg, Redactor::default(), Arc::new(Clicks));
    notify_rt::clear_missed();

    // A session's notification: the click asks for that session, not the inbox.
    let id = SessionId::new();
    let r = NotifyRequest::new(NotifyKind::SessionDone, "api", "done").session(id.clone());
    let out = n.send_with(&r, ctx(100, false), Notifier::click_action(&r));
    assert!(matches!(out, Ok(NotifyOutcome::Shown)));
    assert_eq!(notify_rt::take_session_request(), Some(id.to_string()));
    assert!(!notify_rt::take_inbox_request());
    assert_eq!(notify_rt::missed(), 1, "shown while away: counted");

    // No session: the inbox, as before.
    let r = NotifyRequest::new(NotifyKind::SessionDone, "other", "done");
    n.send_with(&r, ctx(200, false), Notifier::click_action(&r))
        .unwrap();
    assert!(notify_rt::take_inbox_request());
    assert_eq!(notify_rt::take_session_request(), None);
    assert_eq!(notify_rt::missed(), 2);

    // Shown with the focus: seen, not missed. A test notification is never counted.
    let r = NotifyRequest::new(NotifyKind::SessionDone, "third", "done");
    n.send_with(&r, ctx(300, true), Box::new(|| {})).unwrap();
    let t = NotifyRequest::new(NotifyKind::Test, "t", "b");
    n.send_with(&t, ctx(400, false), Box::new(|| {})).unwrap();
    assert_eq!(notify_rt::missed(), 2);
    notify_rt::clear_missed();
}
