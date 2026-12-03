use neil_core::config::Thresholds;
use neil_rules::ContextUsage;
use neil_vt::{DecisionPrompt, Probe};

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
}

impl WatchState {
    pub fn context_usage(&self) -> Option<ContextUsage> {
        ContextUsage::resolve(self.context_report_pct, self.context_pct)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WatchEvent {
    Stall { secs: u64 },
    Resumed,
    Decision(DecisionPrompt),
    DecisionCleared,
    ContextHigh(u8),
}

/// Pure, edge-triggered (a decision fires on every change of prompt). A pending decision suppresses stall (the decision matters more).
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
    if !s.stalled && s.decision.is_none() && prev.fp.is_some() && quiet >= th.watchdog_secs {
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
