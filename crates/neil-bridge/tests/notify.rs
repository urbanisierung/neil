#![allow(clippy::field_reassign_with_default)]
use neil_bridge::*;
use neil_core::{Light, config::NotifyCfg, config::NotifyKind as KindCfg};
use neil_runner::Redactor;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Rec(Mutex<Vec<Toast>>);
impl ToastBackend for Rec {
    fn show(
        &self,
        t: &Toast,
        click: Box<dyn FnOnce() + Send>,
    ) -> Result<(), neil_bridge::BridgeError> {
        self.0.lock().unwrap().push(t.clone());
        click();
        Ok(())
    }
}

fn ctx(now: i64) -> NotifyCtx {
    NotifyCtx {
        now,
        minute_of_day: 12 * 60,
        focused: false,
        muted: false,
    }
}
fn nf(cfg: NotifyCfg) -> (Notifier, Arc<Rec>) {
    let b = Arc::new(Rec::default());
    (Notifier::new(cfg, Redactor::default(), b.clone()), b)
}
fn req(k: NotifyKind) -> NotifyRequest {
    NotifyRequest::new(k, "api", "needs you")
}
fn skipped(n: &Notifier, r: &NotifyRequest, c: NotifyCtx) -> Option<NotifySkip> {
    match n.send_with(r, c, Box::new(|| {})).unwrap() {
        NotifyOutcome::Skipped(s) => Some(s),
        NotifyOutcome::Shown => None,
    }
}

#[test]
fn global_and_kind_switches() {
    let mut c = NotifyCfg::default();
    c.enabled = false;
    let (n, b) = nf(c.clone());
    assert_eq!(
        skipped(&n, &req(NotifyKind::SessionDone), ctx(0)),
        Some(NotifySkip::Disabled)
    );
    assert!(b.0.lock().unwrap().is_empty());
    c.enabled = true;
    c.kinds.insert(
        "ci_failed".into(),
        KindCfg {
            enabled: Some(false),
            ..Default::default()
        },
    );
    let (n, _) = nf(c);
    assert_eq!(
        skipped(&n, &req(NotifyKind::CiFailed), ctx(0)),
        Some(NotifySkip::KindDisabled)
    );
    assert_eq!(skipped(&n, &req(NotifyKind::SessionDone), ctx(0)), None);
}

#[test]
fn set_cfg_applies_to_the_next_send() {
    let (n, _) = nf(NotifyCfg::default());
    assert_eq!(skipped(&n, &req(NotifyKind::SessionDone), ctx(0)), None);
    let mut off = NotifyCfg::default();
    off.enabled = false;
    n.set_cfg(off.clone());
    assert_eq!(*n.cfg(), off);
    assert_eq!(
        skipped(&n, &req(NotifyKind::SessionDone), ctx(100)),
        Some(NotifySkip::Disabled)
    );
}

#[test]
fn test_kind_bypasses_policy() {
    let mut c = NotifyCfg::default();
    c.enabled = false;
    let (n, b) = nf(c);
    let mut x = ctx(0);
    x.muted = true;
    x.focused = true;
    assert_eq!(skipped(&n, &req(NotifyKind::Test), x), None);
    assert_eq!(b.0.lock().unwrap().len(), 1);
}

#[test]
fn focus_and_mute() {
    let (n, _) = nf(NotifyCfg::default());
    let mut x = ctx(0);
    x.focused = true;
    assert_eq!(
        skipped(&n, &req(NotifyKind::SessionDone), x),
        Some(NotifySkip::Focused)
    );
    x.muted = true;
    x.focused = false;
    assert_eq!(
        skipped(&n, &req(NotifyKind::SessionDone), x),
        Some(NotifySkip::Muted)
    );
    let mut c = NotifyCfg::default();
    c.only_when_unfocused = false;
    let (n, _) = nf(c);
    let mut x = ctx(0);
    x.focused = true;
    assert_eq!(skipped(&n, &req(NotifyKind::SessionDone), x), None);
}

#[test]
fn quiet_hours_wrap_and_critical() {
    assert!(in_quiet("22:00", "07:00", 23 * 60));
    assert!(in_quiet("22:00", "07:00", 3 * 60));
    assert!(!in_quiet("22:00", "07:00", 12 * 60));
    assert!(in_quiet("09:00", "17:00", 9 * 60));
    assert!(!in_quiet("09:00", "17:00", 17 * 60));
    assert!(!in_quiet("", "", 0));
    let mut c = NotifyCfg::default();
    c.quiet.start = "11:00".into();
    c.quiet.end = "13:00".into();
    let (n, _) = nf(c.clone());
    assert_eq!(
        skipped(&n, &req(NotifyKind::SessionDone), ctx(0)),
        Some(NotifySkip::QuietHours)
    );
    c.quiet.allow_critical = true;
    c.urgency = "critical".into();
    let (n, _) = nf(c);
    assert_eq!(skipped(&n, &req(NotifyKind::SessionDone), ctx(0)), None);
}

#[test]
fn dedupe_and_rate_limit() {
    let mut c = NotifyCfg::default();
    c.dedupe_secs = 30;
    c.max_per_minute = 2;
    let (n, _) = nf(c);
    let r = req(NotifyKind::SessionDone);
    assert_eq!(skipped(&n, &r, ctx(100)), None);
    assert_eq!(skipped(&n, &r, ctx(110)), Some(NotifySkip::Duplicate));
    assert_eq!(skipped(&n, &r, ctx(131)), None);
    let r2 = NotifyRequest::new(NotifyKind::SessionDone, "other", "x");
    assert_eq!(skipped(&n, &r2, ctx(132)), Some(NotifySkip::RateLimited));
    assert_eq!(skipped(&n, &r2, ctx(200)), None);
}

#[test]
fn sound_resolution_and_urgency() {
    let mut c = NotifyCfg::default();
    c.sound_name = "Glass".into();
    c.kinds.insert(
        "session_failed".into(),
        KindCfg {
            sound_file: Some("/s/f.wav".into()),
            urgency: Some("critical".into()),
            ..Default::default()
        },
    );
    c.kinds.insert(
        "session_done".into(),
        KindCfg {
            sound: Some(false),
            ..Default::default()
        },
    );
    let (n, b) = nf(c);
    for k in [
        NotifyKind::QuestionWaiting,
        NotifyKind::SessionFailed,
        NotifyKind::SessionDone,
    ] {
        n.send_with(&req(k), ctx(0), Box::new(|| {})).unwrap();
    }
    let t = b.0.lock().unwrap().clone();
    assert_eq!(t[0].sound, Sound::Name("Glass".into()));
    assert_eq!(t[1].sound, Sound::File("/s/f.wav".into()));
    assert_eq!(t[1].urgency, NotifyUrgency::Critical);
    assert_eq!(t[2].sound, Sound::Silent);
    assert_eq!(
        nf(NotifyCfg::default())
            .0
            .decide(&req(NotifyKind::WorkflowDone), ctx(0))
            .unwrap()
            .sound,
        Sound::Default
    );
}

#[test]
fn text_is_redacted_cleaned_and_clipped() {
    let (n, b) = nf(NotifyCfg::default());
    let r = NotifyRequest::new(
        NotifyKind::SessionDone,
        "t\u{1b}[31m",
        format!("key ghp_{} {}", "a".repeat(36), "word ".repeat(100)),
    );
    n.send_with(&r, ctx(0), Box::new(|| {})).unwrap();
    let t = b.0.lock().unwrap()[0].clone();
    assert!(!t.body.contains("ghp_"), "{}", t.body);
    assert!(!t.title.contains('\u{1b}'));
    assert!(t.body.chars().count() <= 160);
}

#[test]
fn click_callback_runs() {
    let (n, _) = nf(NotifyCfg::default());
    let hit = Arc::new(Mutex::new(false));
    let h = hit.clone();
    n.send_with(
        &req(NotifyKind::SessionDone),
        ctx(0),
        Box::new(move || *h.lock().unwrap() = true),
    )
    .unwrap();
    assert!(*hit.lock().unwrap());
}

#[test]
fn rule_to_kind() {
    let c = NotifyCfg::default();
    let k = |r, l| NotifyKind::for_rule(&c, r, l);
    assert_eq!(k("needs_me", Light::Red), NotifyKind::QuestionWaiting);
    assert_eq!(k("ci_failed", Light::Red), NotifyKind::CiFailed);
    assert_eq!(k("review_comment", Light::Blue), NotifyKind::ReviewComment);
    assert_eq!(k("session_failed", Light::Red), NotifyKind::SessionFailed);
    assert_eq!(k("finished", Light::Green), NotifyKind::SessionDone);
    assert_eq!(k("zzz", Light::Red), NotifyKind::QuestionWaiting);
    let mut c = NotifyCfg::default();
    c.rules.insert("zzz".into(), "workflow_done".into());
    assert_eq!(
        NotifyKind::for_rule(&c, "zzz", Light::Red),
        NotifyKind::WorkflowDone
    );
}

#[test]
fn global_send_without_install_is_unsupported() {
    // Not installed in this test binary.
    assert!(send_notification(&req(NotifyKind::Test)).is_err());
}

/// Fails the first `fail` shows, then records like `Rec`.
#[derive(Default)]
struct Flaky {
    fail: Mutex<u32>,
    shown: Mutex<Vec<Toast>>,
}
impl ToastBackend for Flaky {
    fn show(&self, t: &Toast, _: Box<dyn FnOnce() + Send>) -> Result<(), neil_bridge::BridgeError> {
        let mut f = self.fail.lock().unwrap();
        if *f > 0 {
            *f -= 1;
            return Err(neil_bridge::BridgeError::Transport("no D-Bus".into()));
        }
        self.shown.lock().unwrap().push(t.clone());
        Ok(())
    }
}

#[test]
fn failed_show_does_not_consume_dedupe_or_rate_budget() {
    let mut c = NotifyCfg::default();
    c.dedupe_secs = 30;
    c.max_per_minute = 1;
    let b = Arc::new(Flaky {
        fail: Mutex::new(2),
        ..Default::default()
    });
    let n = Notifier::new(c, Redactor::default(), b.clone());
    let r = req(NotifyKind::SessionDone);
    assert!(n.send_with(&r, ctx(100), Box::new(|| {})).is_err());
    let other = NotifyRequest::new(NotifyKind::SessionDone, "other", "x");
    assert!(n.send_with(&other, ctx(101), Box::new(|| {})).is_err());
    // Neither failure counts: the same notification is not a duplicate, and the
    // rate budget (1 per minute) is still free.
    assert_eq!(skipped(&n, &r, ctx(102)), None);
    assert_eq!(b.shown.lock().unwrap().len(), 1);
    // A shown one does count.
    assert_eq!(skipped(&n, &r, ctx(103)), Some(NotifySkip::Duplicate));
    assert_eq!(skipped(&n, &other, ctx(104)), Some(NotifySkip::RateLimited));
}

#[test]
fn kinds_match_the_config_list() {
    let names: Vec<_> = NotifyKind::ALL.iter().map(|k| k.as_str()).collect();
    assert_eq!(names, neil_core::config::NOTIFY_KINDS);
    assert_eq!(
        NotifyKind::parse("budget_warn"),
        Some(NotifyKind::BudgetWarn)
    );
    assert_eq!(NotifyKind::parse("limit_hit"), Some(NotifyKind::LimitHit));
    assert_eq!(NotifyKind::LimitReset.as_str(), "limit_reset");
}

#[test]
fn per_repo_and_per_session_mute() {
    let muted_session = neil_core::ids::SessionId::new();
    let mut c = NotifyCfg::default();
    c.mute_repos = vec!["Acme/Api".into()];
    c.mute_sessions = vec![muted_session.to_string()];
    let (n, b) = nf(c);
    let in_repo = |repo: &str| req(NotifyKind::QuestionWaiting).repo(repo);
    // config: a muted repo (slugs compare without case), a muted session
    assert_eq!(
        skipped(&n, &in_repo("acme/api"), ctx(0)),
        Some(NotifySkip::RepoMuted)
    );
    assert_eq!(
        skipped(
            &n,
            &req(NotifyKind::QuestionWaiting).session(muted_session),
            ctx(0)
        ),
        Some(NotifySkip::SessionMuted)
    );
    // the session's own mute mark (stored overlay), whatever the config says
    assert_eq!(
        skipped(&n, &in_repo("acme/web").muted(true), ctx(0)),
        Some(NotifySkip::SessionMuted)
    );
    // runtime: a repo muted until restart, and unmuted again
    neil_core::notify_rt::set_repo_muted("Acme/Runtime-Demo", true);
    assert_eq!(
        skipped(&n, &in_repo("acme/runtime-demo"), ctx(0)),
        Some(NotifySkip::RepoMuted)
    );
    neil_core::notify_rt::set_repo_muted("acme/runtime-demo", false);
    assert_eq!(skipped(&n, &in_repo("acme/runtime-demo"), ctx(0)), None);
    // another repo and session are shown; the existing dedupe still applies
    let other = req(NotifyKind::QuestionWaiting)
        .repo("acme/web")
        .session(neil_core::ids::SessionId::new());
    assert_eq!(skipped(&n, &other, ctx(1)), None);
    assert_eq!(skipped(&n, &other, ctx(2)), Some(NotifySkip::Duplicate));
    assert_eq!(b.0.lock().unwrap().len(), 2);
    // a test notification ignores mutes, like the other switches
    assert_eq!(
        skipped(&n, &req(NotifyKind::Test).muted(true), ctx(3)),
        None
    );
}

#[tokio::test]
async fn bridge_carries_repo_and_mute_to_the_policy() {
    let mut c = NotifyCfg::default();
    c.mute_repos = vec!["acme/api".into()];
    let (n, b) = nf(c);
    let n = Arc::new(n);
    let bridge = OsNotifyBridge::with_notifier(n.clone());
    let m = |repo: &str, muted: bool| Outbound {
        session_id: neil_core::ids::SessionId::new(),
        title: "demo".into(),
        text: "needs_you: needs_me".into(),
        light: Light::Red,
        thread: None,
        detail: None,
        repo: Some(repo.into()),
        muted,
    };
    bridge.notify(&m("acme/api", false)).await.unwrap();
    bridge.notify(&m("acme/web", true)).await.unwrap();
    bridge.notify(&m("acme/web", false)).await.unwrap();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while b.0.lock().unwrap().is_empty() && std::time::Instant::now() < end {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert_eq!(b.0.lock().unwrap().len(), 1, "only the unmuted one");
}
