use neil_core::config::Thresholds;
use neil_orchestrator::watchdog::*;
use neil_vt::{DecisionKind, DecisionPrompt, Probe};
use std::time::Duration;

fn th() -> Thresholds {
    Thresholds {
        watchdog_secs: 900,
        context_warn_pct: 80,
        poll_secs: 5,
        auto_archive_after_secs: 3600,
    }
}
fn p(fp: u8, d: bool, ctx: Option<u8>) -> Probe {
    Probe {
        decision: d.then(|| DecisionPrompt {
            kind: DecisionKind::YesNo,
            line: "ok? (y/n)".into(),
            fp: [7; 32],
            dialog: [7; 32],
        }),
        context_pct: ctx,
        context_report_pct: None,
        fingerprint: [fp; 32],
    }
}

#[test]
fn stall_fires_once_at_threshold_and_resumes() {
    let (s, e) = assess(&WatchState::default(), &p(1, false, None), 1000, &th());
    assert!(e.is_empty());
    let (s, e) = assess(&s, &p(1, false, None), 1899, &th());
    assert!(e.is_empty());
    let (s, e) = assess(&s, &p(1, false, None), 1900, &th());
    assert_eq!(e, vec![WatchEvent::Stall { secs: 900 }]);
    let (s, e) = assess(&s, &p(1, false, None), 5000, &th());
    assert!(e.is_empty(), "no repeat");
    let (_, e) = assess(&s, &p(2, false, None), 5001, &th());
    assert_eq!(e, vec![WatchEvent::Resumed]);
}

#[test]
fn decision_edges_and_suppresses_stall() {
    let (s, _) = assess(&WatchState::default(), &p(1, false, None), 0, &th());
    let (s, e) = assess(&s, &p(2, true, None), 10, &th());
    assert!(matches!(e.as_slice(), [WatchEvent::Decision(_)]));
    let (s, e) = assess(&s, &p(2, true, None), 5000, &th());
    assert!(e.is_empty(), "decision pending: no stall, no repeat");
    let (_, e) = assess(&s, &p(3, false, None), 5001, &th());
    assert_eq!(e, vec![WatchEvent::DecisionCleared]);
}

#[test]
fn context_threshold_edge() {
    let (s, e) = assess(&WatchState::default(), &p(1, false, Some(79)), 0, &th());
    assert!(e.is_empty());
    let (s, e) = assess(&s, &p(2, false, Some(80)), 1, &th());
    assert_eq!(e, vec![WatchEvent::ContextHigh(80)]);
    let (s, e) = assess(&s, &p(3, false, Some(95)), 2, &th());
    assert!(e.is_empty());
    let (s, _) = assess(&s, &p(4, false, Some(10)), 3, &th());
    let (_, e) = assess(&s, &p(5, false, Some(90)), 4, &th());
    assert_eq!(e, vec![WatchEvent::ContextHigh(90)]);
}

/// S-05: Q1 replaced by Q2 without a clear in between is a new decision (its question must
/// be recorded again); a status-line redraw of the same prompt is not.
#[test]
fn decision_fires_again_when_the_prompt_changes() {
    let q = |screen: u8, prompt: u8| Probe {
        decision: Some(DecisionPrompt {
            kind: DecisionKind::YesNo,
            line: "ok? (y/n)".into(),
            fp: [prompt; 32],
            dialog: [prompt; 32],
        }),
        context_pct: None,
        context_report_pct: None,
        fingerprint: [screen; 32],
    };
    let (s, e) = assess(&WatchState::default(), &q(1, 10), 0, &th());
    assert!(matches!(e.as_slice(), [WatchEvent::Decision(d)] if d.fp == [10; 32]));
    let (s, e) = assess(&s, &q(2, 10), 1, &th());
    assert!(e.is_empty(), "same prompt, other screen: no new decision");
    let (_, e) = assess(&s, &q(3, 11), 2, &th());
    assert!(
        matches!(e.as_slice(), [WatchEvent::Decision(d)] if d.fp == [11; 32]),
        "{e:?}"
    );
}

#[test]
fn report_is_sticky_and_beats_status_line() {
    let mut pr = p(1, false, Some(70));
    let (s, _) = assess(&WatchState::default(), &pr, 0, &th());
    assert!(s.context_usage().unwrap().is_estimate);
    pr.context_report_pct = Some(20);
    let (s, _) = assess(&s, &pr, 1, &th());
    pr.context_report_pct = None; // report scrolled off; status line ticks
    pr.context_pct = Some(75);
    let (s, _) = assess(&s, &pr, 2, &th());
    let u = s.context_usage().unwrap();
    assert_eq!((u.percent, u.is_estimate), (20, false));
}

// ---- screen probes (neil_vt::screen_state) ----

use neil_vt::{Blocked, BlockedKind, ScreenState};

fn scr(working: bool, idle: bool) -> ScreenState {
    ScreenState {
        input_ready: idle || working,
        working,
        turn_idle: idle,
        turn_done: idle.then(|| "✻ Baked for 3s".to_string()),
        ..Default::default()
    }
}

fn trust() -> ScreenState {
    ScreenState {
        blocked: Some(Blocked {
            kind: BlockedKind::TrustFolder,
            summary: "Trust this folder? /w".into(),
        }),
        ..Default::default()
    }
}

#[test]
fn blocked_screen_edges() {
    let s = WatchState::default();
    let (s, e) = assess_screen(&s, &trust(), Duration::ZERO);
    assert_eq!(
        e,
        vec![WatchEvent::Blocked(Blocked {
            kind: BlockedKind::TrustFolder,
            summary: "Trust this folder? /w".into()
        })]
    );
    let (s, e) = assess_screen(&s, &trust(), Duration::ZERO);
    assert!(e.is_empty(), "no repeat while the same screen stays");
    let (_, e) = assess_screen(&s, &scr(false, true), Duration::ZERO);
    assert_eq!(e, vec![WatchEvent::BlockedCleared]);
}

#[test]
fn blocked_screen_suppresses_stall() {
    let (s, _) = assess(&WatchState::default(), &p(1, false, None), 0, &th());
    let (s, _) = assess_screen(&s, &trust(), Duration::ZERO);
    let (_, e) = assess(&s, &p(1, false, None), 5000, &th());
    assert!(e.is_empty(), "{e:?}");
}

#[test]
fn turn_done_after_idle_duration_then_working_again() {
    let at = Duration::from_millis;
    let s = WatchState::default();
    // idle before any turn ran (prompt not submitted yet): nothing
    let (s, e) = assess_screen(&s, &scr(false, true), at(0));
    assert!(e.is_empty());
    let (s, e) = assess_screen(&s, &scr(false, true), at(5000));
    assert!(e.is_empty());
    let (s, e) = assess_screen(&s, &scr(true, false), at(5100));
    assert_eq!(e, vec![WatchEvent::Working]);
    let (s, e) = assess_screen(&s, &scr(true, false), at(5200));
    assert!(e.is_empty(), "one working edge per turn");
    let (s, e) = assess_screen(&s, &scr(false, true), at(6000));
    assert!(e.is_empty(), "idle must hold for IDLE_AFTER");
    // many reads close together do not make it idle sooner (reads are not evenly spaced)
    let (s, e) = assess_screen(&s, &scr(false, true), at(6100));
    assert!(e.is_empty());
    let (s, e) = assess_screen(&s, &scr(false, true), at(6000) + IDLE_AFTER - at(1));
    assert!(e.is_empty());
    // a flicker back to working before it settles restarts the wait, no event
    let (s, e) = assess_screen(&s, &scr(true, false), at(6800));
    assert!(e.is_empty());
    let (s, e) = assess_screen(&s, &scr(false, true), at(7000));
    assert!(e.is_empty());
    let (s, e) = assess_screen(&s, &scr(false, true), at(7000) + IDLE_AFTER);
    assert_eq!(
        e,
        vec![WatchEvent::Idle {
            turn_done: Some("✻ Baked for 3s".into())
        }]
    );
    let (s, e) = assess_screen(&s, &scr(false, true), at(60_000));
    assert!(e.is_empty(), "no repeat");
    let (_, e) = assess_screen(&s, &scr(true, false), at(60_100));
    assert_eq!(e, vec![WatchEvent::Working]);
}

#[test]
fn stall_hash_ignores_spinner_and_timer_rows_only() {
    let screen = |spin: &str, body: &str| format!("⏺ {body}\n\n{spin}\n❯ \n  esc to interrupt\n");
    let a = stall_hash(&screen(
        "✻ Pondering… (3s · ↑ 1.2k tokens)",
        "Reading files",
    ));
    let b = stall_hash(&screen(
        "✶ Pondering… (904s · ↑ 9.9k tokens)",
        "Reading files",
    ));
    assert_eq!(a, b, "only the spinner row moved");
    let c = stall_hash(&screen("✶ Pondering… (904s)", "Editing files"));
    assert_ne!(a, c, "real output");
    // The finished-turn line is content, not a spinner.
    assert_ne!(a, stall_hash(&screen("✻ Baked for 3s", "Reading files")));
}

#[test]
fn spinner_only_changes_stall_but_whole_screen_fp_is_kept() {
    let (s, _) = assess_at(
        &WatchState::default(),
        &p(1, false, None),
        [7; 32],
        0,
        &th(),
    );
    let (s, e) = assess_at(&s, &p(2, false, None), [7; 32], 899, &th());
    assert!(e.is_empty());
    assert_eq!(s.fp, Some([2; 32]), "guards see every row");
    let (s, e) = assess_at(&s, &p(3, false, None), [7; 32], 900, &th());
    assert_eq!(e, vec![WatchEvent::Stall { secs: 900 }]);
    let (_, e) = assess_at(&s, &p(4, false, None), [8; 32], 901, &th());
    assert_eq!(e, vec![WatchEvent::Resumed]);
}

#[test]
fn idle_after_a_finished_turn_never_stalls() {
    let (s, _) = assess(&WatchState::default(), &p(1, false, None), 0, &th());
    let (s, _) = assess_screen(&s, &scr(true, false), Duration::ZERO);
    let (s, _) = assess_screen(&s, &scr(false, true), Duration::from_secs(1));
    let (s, e) = assess_screen(&s, &scr(false, true), Duration::from_secs(2));
    assert!(matches!(e.as_slice(), [WatchEvent::Idle { .. }]));
    let (_, e) = assess(&s, &p(1, false, None), 100_000, &th());
    assert!(e.is_empty(), "{e:?}");
}

#[test]
fn permission_hint_waits_two_seconds_for_the_scrape() {
    use Hint::*;
    let at = Duration::from_secs(100);
    let ms = |m: u64| at + Duration::from_millis(m);
    // The screen shows the ask (now or later): the hook and the scrape agree.
    assert_eq!(assess_hint(true, false, at, ms(0)), Agree);
    assert_eq!(assess_hint(true, false, at, ms(5000)), Agree);
    assert_eq!(assess_hint(true, true, at, ms(10)), Agree);
    // Nothing readable yet: wait, then look again at the deadline.
    assert_eq!(assess_hint(false, false, at, ms(0)), Wait(ms(2000)));
    assert_eq!(assess_hint(false, false, at, ms(1999)), Wait(ms(2000)));
    // Still nothing after 2 s: a screen Neil cannot read needs the person.
    assert_eq!(assess_hint(false, false, at, ms(2000)), Unknown);
    assert_eq!(assess_hint(false, false, at, ms(60_000)), Unknown);
    // A turn is running again (the prompt was answered meanwhile): the hint is stale.
    assert_eq!(assess_hint(false, true, at, ms(2000)), Stale);
    assert_eq!(assess_hint(false, true, at, ms(100)), Wait(ms(2000)));
    assert_eq!(HOOK_SCRAPE_WAIT, Duration::from_secs(2));
}

#[test]
fn unknown_screen_suppresses_stall_until_the_screen_changes() {
    let s = WatchState {
        unknown_screen: true,
        ..assess(&WatchState::default(), &p(1, false, None), 1000, &th()).0
    };
    let (s, e) = assess(&s, &p(1, false, None), 5000, &th());
    assert!(e.is_empty() && s.unknown_screen, "no stall over an ask");
    let (s, _) = assess(&s, &p(2, false, None), 5001, &th());
    assert!(!s.unknown_screen, "the screen moved on");
}

#[test]
fn maybe_waiting_needs_quiet_and_a_visible_cursor_and_fires_once() {
    let read = assess(&WatchState::default(), &p(1, false, None), 1000, &th()).0;
    let secs = Duration::from_secs;
    assert_eq!(MAYBE_WAITING_AFTER, secs(3));
    // Output still fresh, or the cursor hidden (a TUI mid-draw): nothing.
    let (s, e) = assess_maybe_waiting(&read, true, Duration::from_millis(2999));
    assert!(e.is_empty() && !s.maybe_waiting);
    let (s, e) = assess_maybe_waiting(&s, false, secs(60));
    assert!(e.is_empty() && !s.maybe_waiting);
    // Never before the screen was read once.
    let (_, e) = assess_maybe_waiting(&WatchState::default(), true, secs(60));
    assert!(e.is_empty());
    // Quiet with the cursor showing: maybe waiting, said once.
    let (s, e) = assess_maybe_waiting(&s, true, secs(3));
    assert_eq!(e, vec![WatchEvent::MaybeWaiting]);
    assert!(s.maybe_waiting);
    let (s, e) = assess_maybe_waiting(&s, true, secs(30));
    assert!(e.is_empty());
    // No stall on top of it; the next change of the screen ends it.
    let (s, e) = assess(&s, &p(1, false, None), 5000, &th());
    assert!(e.is_empty() && s.maybe_waiting);
    let (s, _) = assess(&s, &p(2, false, None), 5001, &th());
    assert!(!s.maybe_waiting);
    let (_, e) = assess_maybe_waiting(&s, true, secs(3));
    assert_eq!(e, vec![WatchEvent::MaybeWaiting], "again after new work");
}
