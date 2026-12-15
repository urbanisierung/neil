use neil_core::config::Thresholds;
use neil_rules::ContextUsage;
use neil_vt::{Blocked, DecisionPrompt, Probe, ScreenState};
use sha2::{Digest, Sha256};
use std::time::Duration;

#[derive(Clone, Debug, Default)]
pub struct WatchState {
    /// [`Probe::fingerprint`] of the last read (the whole screen; what guards bind to).
    pub fp: Option<[u8; 32]>,
    /// [`stall_hash`] of the last read: the screen without its spinner / timer rows.
    pub stall_fp: Option<[u8; 32]>,
    /// When `stall_fp` last changed, in seconds of the caller's monotonic clock.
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
    /// Since when (monotonic) the input box has sat idle after a turn ran; `None` while a
    /// turn runs or once `vt.idle` was reported.
    pub idle_since: Option<Duration>,
    /// `vt.idle` was reported: the last turn finished and nothing ran since.
    pub idle: bool,
    /// `detect.unknown_screen` was reported and the screen has not changed since.
    pub unknown_screen: bool,
    /// Counted as silent (`crate::hooks::detect`) and nothing came from it since.
    pub silent: bool,
    /// `vt.maybe_waiting` was reported and the screen has not changed since.
    pub maybe_waiting: bool,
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
    /// The turn finished: idle input box for [`IDLE_AFTER`] after work was seen.
    Idle {
        turn_done: Option<String>,
    },
    /// A hook said a permission prompt is up and the screen shows none Neil can read.
    UnknownScreen,
    /// An agent whose prompts Neil cannot read went quiet with its cursor showing.
    MaybeWaiting,
}

/// How long an agent without screen signals must print nothing before it may be waiting.
pub const MAYBE_WAITING_AFTER: Duration = Duration::from_secs(3);

/// Pure. For an agent whose prompts Neil cannot read (opencode): no output for
/// [`MAYBE_WAITING_AFTER`] (`quiet_for`) while the terminal cursor shows (a TUI that is
/// drawing or animating hides it or keeps printing) is reported once as "maybe waiting".
/// Low confidence: a hint on the board, not an ask. A bell or a title change is output, so
/// the read that follows it is what judges. Ends with the next change of the screen
/// ([`assess_at`]).
pub fn assess_maybe_waiting(
    prev: &WatchState,
    cursor_visible: bool,
    quiet_for: Duration,
) -> (WatchState, Vec<WatchEvent>) {
    let mut s = prev.clone();
    let seen = prev.stall_fp.is_some();
    if seen && !s.maybe_waiting && cursor_visible && quiet_for >= MAYBE_WAITING_AFTER {
        s.maybe_waiting = true;
        return (s, vec![WatchEvent::MaybeWaiting]);
    }
    (s, vec![])
}

/// How long the screen may take to show the prompt a permission hook announced.
pub const HOOK_SCRAPE_WAIT: Duration = Duration::from_secs(2);

/// What a pending permission hint means at one read of the screen ([`assess_hint`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hint {
    /// The screen shows an ask: hook and scrape agree.
    Agree,
    /// Nothing readable yet: read again at this (monotonic) time.
    Wait(Duration),
    /// A turn runs again: the prompt was answered before the screen was judged.
    Stale,
    /// [`HOOK_SCRAPE_WAIT`] passed with no ask on screen: one Neil cannot read.
    Unknown,
}

/// Pure. A hook of the session's claude said at `hint_at` that a permission prompt is up.
/// `asking`: the screen read at `now` shows a prompt or a blocking screen; `spinner`: it
/// shows a running turn. The hook alone decides nothing: the screen gets
/// [`HOOK_SCRAPE_WAIT`] to show the ask, and only then is the session reported as an
/// unknown screen (needs the person; never answered by Neil).
pub fn assess_hint(asking: bool, spinner: bool, hint_at: Duration, now: Duration) -> Hint {
    if asking {
        Hint::Agree
    } else if now.saturating_sub(hint_at) < HOOK_SCRAPE_WAIT {
        Hint::Wait(hint_at + HOOK_SCRAPE_WAIT)
    } else if spinner {
        Hint::Stale
    } else {
        Hint::Unknown
    }
}

/// How long the input box must stay idle after a turn before `vt.idle` is reported, seen on
/// at least two reads (the spinner can be off the screen for a moment between two steps of
/// a turn). A duration, not a count of reads: reads are not evenly spaced.
pub const IDLE_AFTER: Duration = Duration::from_millis(700);

/// Hash of the screen for stall detection: every row but the ones that move while nothing
/// happens (the spinner row with its timer and token count, the `esc to interrupt` hint).
/// A session whose spinner turns for [`Thresholds::watchdog_secs`] with no other change is
/// stalled. Not the guard fingerprint ([`Probe::fingerprint`]), which covers every row.
pub fn stall_hash(screen: &str) -> [u8; 32] {
    let mut h = Sha256::new();
    for row in screen.lines().filter(|r| !volatile_row(r)) {
        h.update(row.as_bytes());
        h.update(b"\n");
    }
    h.finalize().into()
}

/// A spinner row (`✻ Pondering… (48s · ↑ 1.2k tokens)`) or a row with the interrupt hint.
fn volatile_row(row: &str) -> bool {
    let t = row.trim();
    if t.to_lowercase().contains("esc to interrupt") {
        return true;
    }
    let mut c = t.chars();
    matches!(c.next(), Some('·' | '✢' | '✳' | '✶' | '✻' | '✽' | '*'))
        && c.next() == Some(' ')
        && t.contains('…')
}

/// Pure, edge-triggered reading of [`neil_vt::screen_state`] at monotonic time `now`: a
/// blocking screen (again when it changes kind or text, cleared when it goes), the start of
/// a turn (once per turn), and its end (idle for [`IDLE_AFTER`] after work was seen; once).
/// Run before [`assess`], which does not report a stall while a screen blocks or after a
/// finished turn.
pub fn assess_screen(
    prev: &WatchState,
    ss: &ScreenState,
    now: Duration,
) -> (WatchState, Vec<WatchEvent>) {
    let mut s = prev.clone();
    let mut ev = vec![];
    match (&prev.blocked, &ss.blocked) {
        (a, Some(b)) if a.as_ref() != Some(b) => ev.push(WatchEvent::Blocked(b.clone())),
        (Some(_), None) => ev.push(WatchEvent::BlockedCleared),
        _ => {}
    }
    s.blocked = ss.blocked.clone();
    if ss.working {
        s.idle_since = None;
        if !prev.working {
            s.working = true;
            s.idle = false;
            ev.push(WatchEvent::Working);
        }
    } else if ss.turn_idle && s.working {
        let since = *s.idle_since.get_or_insert(now);
        if now.saturating_sub(since) >= IDLE_AFTER {
            s.working = false;
            s.idle_since = None;
            s.idle = true;
            ev.push(WatchEvent::Idle {
                turn_done: ss.turn_done.clone(),
            });
        }
    } else {
        s.idle_since = None;
    }
    (s, ev)
}

/// Pure, edge-triggered (a decision fires on every change of prompt). A pending decision,
/// blocking screen or unknown screen suppresses stall (the person matters more), as does an idle input box
/// after a finished turn (nothing is running, so nothing is stuck).
/// `now`: seconds on a monotonic clock (a wall clock that steps would fake a stall).
pub fn assess(
    prev: &WatchState,
    probe: &Probe,
    now: i64,
    th: &Thresholds,
) -> (WatchState, Vec<WatchEvent>) {
    assess_at(prev, probe, probe.fingerprint, now, th)
}

/// [`assess`] with the screen's [`stall_hash`]: quiet time is counted from its last change,
/// so rows that only animate do not hide a stall.
pub fn assess_at(
    prev: &WatchState,
    probe: &Probe,
    stall_fp: [u8; 32],
    now: i64,
    th: &Thresholds,
) -> (WatchState, Vec<WatchEvent>) {
    let mut s = prev.clone();
    let mut ev = vec![];
    s.fp = Some(probe.fingerprint);
    if prev.stall_fp != Some(stall_fp) {
        s.stall_fp = Some(stall_fp);
        s.last_change = now;
        s.unknown_screen = false;
        s.maybe_waiting = false;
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
        && !s.unknown_screen
        && !s.maybe_waiting
        && prev.stall_fp.is_some()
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
