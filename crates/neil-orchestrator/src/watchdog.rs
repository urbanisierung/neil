use neil_core::config::Thresholds;
use neil_rules::ContextUsage;
use neil_vt::{Blocked, DecisionPrompt, Probe, ScreenState};

#[derive(Clone, Debug, Default)]
pub struct WatchState {
    pub fp: Option<[u8; 32]>,
    pub last_change: i64,
    pub stalled: bool,
    pub decision: Option<DecisionPrompt>,
    pub context_high: bool,
    /// Last status-line percent (estimate).
    pub context_pct: Option<u8>,
    /// Last `/context` report percent (canonical); sticky: the report scrolls off screen.
    pub context_report_pct: Option<u8>,
    /// The blocking first-run screen last reported (`vt.blocked`), while it stays.
    pub blocked: Option<Blocked>,
    /// `vt.working` was reported for the current turn.
    pub working: bool,
    /// Consecutive ticks the input box sat idle after a turn ran.
    pub idle_ticks: u8,
    /// `vt.idle` was reported: the last turn finished and nothing ran since.
    pub idle: bool,
}

impl WatchState {
    pub fn context_usage(&self) -> Option<ContextUsage> {
        ContextUsage::resolve(self.context_report_pct, self.context_pct)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WatchEvent {
    Stall {
        secs: u64,
    },
    Resumed,
    Decision(DecisionPrompt),
    DecisionCleared,
    ContextHigh(u8),
    /// A first-run / trust / login / press-enter screen waits for the person.
    Blocked(Blocked),
    BlockedCleared,
    /// A turn started running (once per turn).
    Working,
    /// The turn finished: idle input box for [`IDLE_TICKS`] ticks after work was seen.
    Idle {
        turn_done: Option<String>,
    },
}

/// Ticks the input box must stay idle after a turn before `vt.idle` is reported.
pub const IDLE_TICKS: u8 = 2;

/// Pure, edge-triggered reading of [`neil_vt::screen_state`]: a blocking screen (again when
/// it changes kind or text, cleared when it goes), the start of a turn (once per turn), and
/// its end (idle for [`IDLE_TICKS`] ticks after work was seen; once). Run before [`assess`],
/// which does not report a stall while a screen blocks or after a finished turn.
pub fn assess_screen(prev: &WatchState, ss: &ScreenState) -> (WatchState, Vec<WatchEvent>) {
    let mut s = prev.clone();
    let mut ev = vec![];
    match (&prev.blocked, &ss.blocked) {
        (a, Some(b)) if a.as_ref() != Some(b) => ev.push(WatchEvent::Blocked(b.clone())),
        (Some(_), None) => ev.push(WatchEvent::BlockedCleared),
        _ => {}
    }
    s.blocked = ss.blocked.clone();
    if ss.working {
        s.idle_ticks = 0;
        if !prev.working {
            s.working = true;
            s.idle = false;
            ev.push(WatchEvent::Working);
        }
    } else if ss.turn_idle && s.working {
        s.idle_ticks = s.idle_ticks.saturating_add(1);
        if s.idle_ticks >= IDLE_TICKS {
            s.working = false;
            s.idle_ticks = 0;
            s.idle = true;
            ev.push(WatchEvent::Idle {
                turn_done: ss.turn_done.clone(),
            });
        }
    } else {
        s.idle_ticks = 0;
    }
    (s, ev)
}

/// Pure, edge-triggered (a decision fires on every change of prompt). A pending decision or
/// blocking screen suppresses stall (the person matters more), as does an idle input box
/// after a finished turn (nothing is running, so nothing is stuck).
pub fn assess(
    prev: &WatchState,
    probe: &Probe,
    now: i64,
    th: &Thresholds,
) -> (WatchState, Vec<WatchEvent>) {
    let mut s = prev.clone();
    let mut ev = vec![];
    if prev.fp != Some(probe.fingerprint) {
        s.fp = Some(probe.fingerprint);
        s.last_change = now;
        if prev.stalled {
            s.stalled = false;
            ev.push(WatchEvent::Resumed);
        }
    }
    match (&prev.decision, &probe.decision) {
        (None, Some(d)) => ev.push(WatchEvent::Decision(d.clone())),
        // A different prompt replaced the one pending: it is a new decision (its question is
        // recorded again, so nothing acts on the previous prompt's question).
        (Some(a), Some(d)) if a.fp != d.fp => ev.push(WatchEvent::Decision(d.clone())),
        (Some(_), None) => ev.push(WatchEvent::DecisionCleared),
        _ => {}
    }
    s.decision = probe.decision.clone();
    let quiet = now.saturating_sub(s.last_change).max(0) as u64;
    if !s.stalled
        && s.decision.is_none()
        && s.blocked.is_none()
        && !s.idle
        && prev.fp.is_some()
        && quiet >= th.watchdog_secs
    {
        s.stalled = true;
        ev.push(WatchEvent::Stall { secs: quiet });
    }
    s.context_pct = probe.context_pct;
    if probe.context_report_pct.is_some() {
        s.context_report_pct = probe.context_report_pct;
    }
    match s.context_usage().map(|u| u.percent) {
        Some(p) if p >= th.context_warn_pct => {
            if !prev.context_high {
                ev.push(WatchEvent::ContextHigh(p));
            }
            s.context_high = true;
        }
        _ => s.context_high = false,
    }
    (s, ev)
}
