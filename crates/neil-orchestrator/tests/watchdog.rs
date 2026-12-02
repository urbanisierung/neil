use neil_core::config::Thresholds;
use neil_orchestrator::watchdog::*;
use neil_vt::{DecisionKind, DecisionPrompt, Probe};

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
        }),
        context_pct: ctx,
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
        }),
        context_pct: None,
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
