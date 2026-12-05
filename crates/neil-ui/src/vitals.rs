//! The Vitals card at the top of the inspector (docs/design/right-sidebar.md 3.1): an activity
//! strip, the context bar and a tokens sparkline. Everything is derived from what the detail
//! loader already read (`SessionDetail`); nothing here does I/O.
use crate::chart::{Axis, Chart, Kind};
use crate::model::{SessionDetail, fmt_age};
use neil_core::Event;
use neil_rules::ContextUsage;

/// Width of the activity strip, in seconds.
pub const WINDOW_SECS: i64 = 2 * 3600;
/// Context bar turns amber / red from these percentages.
pub const CONTEXT_AMBER: u8 = 70;
pub const CONTEXT_RED: u8 = 85;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Run {
    Working,
    /// Waiting on the user (a decision or a blocked prompt is open).
    Waiting,
    Idle,
}

impl Run {
    pub fn class(self) -> &'static str {
        match self {
            Run::Working => "vt-seg-work",
            Run::Waiting => "vt-seg-wait",
            Run::Idle => "vt-seg-idle",
        }
    }
    fn word(self) -> &'static str {
        match self {
            Run::Working => "Working",
            Run::Waiting => "Waiting on you",
            Run::Idle => "Idle",
        }
    }
}

/// One coloured stretch of the strip; `pct` of the strip's width.
#[derive(Clone, Debug, PartialEq)]
pub struct Seg {
    pub kind: Run,
    pub start: i64,
    pub end: i64,
    pub pct: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ActivityView {
    pub segs: Vec<Seg>,
    /// "Waiting on you · 12m".
    pub caption: String,
    /// "last 2 h", or "since start" when the session is younger.
    pub span: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Ok,
    Amber,
    Red,
}

impl Level {
    pub fn class(self) -> &'static str {
        match self {
            Level::Ok => "vt-ctx-ok",
            Level::Amber => "vt-ctx-amber",
            Level::Red => "vt-ctx-red",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextBar {
    pub percent: u8,
    /// "42%" or "~42%" (an estimate).
    pub label: String,
    pub level: Level,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TokensView {
    /// 24 hourly points, no axes (`Kind::Spark`).
    pub chart: Chart,
    /// "84.2k" over the last 24 h.
    pub total: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VitalsView {
    pub activity: Option<ActivityView>,
    pub context: Option<ContextBar>,
    pub tokens: Option<TokensView>,
}

/// What the event does to the run state: `Some(Some(run))` sets it, `Some(None)` ends the
/// session, `None` is no change. `cur` matters for plain output activity, which does not
/// end a wait.
fn step(kind: &str, cur: Option<Run>) -> Option<Option<Run>> {
    Some(Some(match kind {
        "session.spawned"
        | "vt.working"
        | "vt.resumed"
        | "vt.decision_cleared"
        | "vt.blocked_cleared"
        | "user.answered"
        | "user.line" => Run::Working,
        "vt.activity" if cur == Some(Run::Waiting) => return None,
        "vt.activity" => Run::Working,
        "vt.idle" | "vt.stall" => Run::Idle,
        "vt.decision" | "vt.blocked" => Run::Waiting,
        "session.exited" | "session.terminated" | "session.failed" | "session.lost" => {
            return Some(None);
        }
        _ => return None,
    }))
}

/// The strip over the last `window` seconds (or since the first event), and the caption for
/// the current run. `None` when the events say nothing about the run state, or nothing
/// happened yet.
pub fn activity(events: &[Event], now: i64, window: i64) -> Option<ActivityView> {
    // Change points: (when, state); `None` = the session ended.
    let mut pts: Vec<(i64, Option<Run>)> = vec![];
    // Oldest first by time (ids and times agree except for rows written afterwards).
    let mut sorted: Vec<&Event> = events.iter().collect();
    sorted.sort_by_key(|e| e.ts);
    for e in sorted {
        let cur = pts.last().and_then(|p| p.1);
        let Some(next) = step(&e.kind, cur) else {
            continue;
        };
        if pts.last().is_some_and(|p| p.1 == next) {
            continue;
        }
        pts.push((e.ts.unix_timestamp().min(now), next));
    }
    let first = pts.first()?.0;
    let start = (now - window).max(first);
    let span = now - start;
    if span < 1 {
        return None;
    }
    let mut segs = vec![];
    for (i, (t, run)) in pts.iter().enumerate() {
        let Some(kind) = *run else { continue };
        let end = pts.get(i + 1).map_or(now, |n| n.0);
        let (a, b) = ((*t).max(start), end.min(now));
        if b > a {
            segs.push(Seg {
                kind,
                start: a,
                end: b,
                pct: (b - a) as f32 * 100.0 / span as f32,
            });
        }
    }
    let (since, run) = *pts.last()?;
    let age = fmt_age((now - since).max(0) as u64);
    let caption = match run {
        Some(r) => format!("{} · {age}", r.word()),
        None => format!("Ended · {age} ago"),
    };
    Some(ActivityView {
        segs,
        caption,
        span: if first >= now - window {
            "since start".into()
        } else {
            format!("last {} h", window / 3600)
        },
    })
}

pub fn context_bar(u: ContextUsage) -> ContextBar {
    ContextBar {
        percent: u.percent.min(100),
        label: u.label(),
        level: match u.percent {
            p if p >= CONTEXT_RED => Level::Red,
            p if p >= CONTEXT_AMBER => Level::Amber,
            _ => Level::Ok,
        },
    }
}

/// 24 hourly points ending with the hour of `now` (zeros for hours without use), and the
/// total; `None` when nothing was used.
pub fn tokens(usage: &[(i64, u64)], now: i64) -> Option<TokensView> {
    let last = now.div_euclid(3600) * 3600;
    let first = last - 23 * 3600;
    let total: u64 = usage
        .iter()
        .filter(|(h, _)| (first..=last).contains(h))
        .map(|u| u.1)
        .sum();
    if total == 0 {
        return None;
    }
    let pts = (0..24)
        .map(|i| {
            let h = first + i * 3600;
            let n: u64 = usage.iter().filter(|u| u.0 == h).map(|u| u.1).sum();
            (h as f64, n as f64)
        })
        .collect();
    Some(TokensView {
        chart: Chart::new("vt-tokens", "tokens", Kind::Spark, Axis::Time, "").series("tokens", pts),
        total: crate::chart::fmt_value(total as f64, ""),
    })
}

/// Height of the card in px at 100 % zoom (see `neil.css`: `.vt-*`).
pub fn height(v: &VitalsView) -> f32 {
    // section label 34 + card padding/margin 26
    let mut h = 34.0 + 26.0;
    if v.activity.is_some() {
        h += 38.0 + 18.0;
    }
    if v.context.is_some() {
        h += 30.0;
    }
    if v.tokens.is_some() {
        h += 48.0;
    }
    h
}

/// The card, or `None` when there is nothing to show.
pub fn vitals(det: &SessionDetail, context: Option<ContextUsage>) -> Option<VitalsView> {
    let v = VitalsView {
        activity: activity(&det.events, det.now, WINDOW_SECS),
        context: context.map(context_bar),
        tokens: tokens(&det.usage, det.now),
    };
    (v.activity.is_some() || v.context.is_some() || v.tokens.is_some()).then_some(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(ts: i64, kind: &str) -> Event {
        Event {
            id: ts,
            session_id: neil_core::SessionId::new(),
            ts: time::OffsetDateTime::from_unix_timestamp(ts).unwrap(),
            kind: kind.into(),
            data: serde_json::json!({}),
        }
    }

    #[test]
    fn waiting_run_caption_and_segments() {
        let now = 10_000;
        let evs = [
            ev(now - 3000, "session.spawned"),
            ev(now - 2000, "vt.activity"),
            ev(now - 720, "vt.decision"),
            ev(now - 600, "vt.activity"), // output does not end a wait
        ];
        let a = activity(&evs, now, WINDOW_SECS).unwrap();
        assert_eq!(a.caption, "Waiting on you · 12m");
        assert_eq!(a.span, "since start");
        let k: Vec<_> = a.segs.iter().map(|s| (s.kind, s.start, s.end)).collect();
        assert_eq!(
            k,
            vec![(Run::Working, 7000, 9280), (Run::Waiting, 9280, 10_000)]
        );
        let sum: f32 = a.segs.iter().map(|s| s.pct).sum();
        assert!((sum - 100.0).abs() < 0.01);
    }

    #[test]
    fn window_clips_and_state_carries_in() {
        let now = 100_000;
        let evs = [
            ev(now - 50_000, "vt.working"),
            ev(now - 3_700, "vt.idle"),
            ev(now - 600, "vt.working"),
        ];
        let a = activity(&evs, now, WINDOW_SECS).unwrap();
        assert_eq!(a.span, "last 2 h");
        assert_eq!(a.caption, "Working · 10m");
        assert_eq!(a.segs[0].kind, Run::Working);
        assert_eq!(a.segs[0].start, now - 7200);
        assert_eq!(a.segs[0].end, now - 3700);
        assert_eq!(a.segs.last().unwrap().end, now);
    }

    #[test]
    fn idle_cleared_and_ended() {
        let now = 20_000;
        let evs = [
            ev(now - 7000, "vt.decision"),
            ev(now - 6000, "user.answered"),
            ev(now - 3600, "vt.stall"),
        ];
        let a = activity(&evs, now, WINDOW_SECS).unwrap();
        assert_eq!(a.caption, "Idle · 1h");
        let kinds: Vec<_> = a.segs.iter().map(|s| s.kind).collect();
        assert_eq!(kinds, vec![Run::Waiting, Run::Working, Run::Idle]);
        let evs = [
            ev(now - 900, "session.spawned"),
            ev(now - 300, "session.exited"),
        ];
        let a = activity(&evs, now, WINDOW_SECS).unwrap();
        assert_eq!(a.caption, "Ended · 5m ago");
        assert_eq!(a.segs.len(), 1);
        assert_eq!(a.segs[0].end, now - 300);
    }

    #[test]
    fn nothing_to_say() {
        assert!(activity(&[], 100, WINDOW_SECS).is_none());
        assert!(activity(&[ev(5, "user.overlay")], 100, WINDOW_SECS).is_none());
        // An event in the same second as `now`: no width yet.
        assert!(activity(&[ev(100, "vt.working")], 100, WINDOW_SECS).is_none());
    }

    #[test]
    fn context_levels() {
        let c = |p| context_bar(ContextUsage::resolve(Some(p), None).unwrap()).level;
        assert_eq!(c(69), Level::Ok);
        assert_eq!(c(70), Level::Amber);
        assert_eq!(c(84), Level::Amber);
        assert_eq!(c(85), Level::Red);
        assert_eq!(c(100), Level::Red);
        let e = context_bar(ContextUsage::resolve(None, Some(42)).unwrap());
        assert_eq!(e.label, "~42%");
    }

    #[test]
    fn tokens_fill_24_hours() {
        let now = 1_000_000 * 3600 + 120;
        let h = 1_000_000 * 3600;
        let t = tokens(&[(h - 3600, 1500), (h, 2500), (h - 30 * 3600, 99)], now).unwrap();
        assert_eq!(t.total, "4k");
        assert_eq!(t.chart.series[0].points.len(), 24);
        assert_eq!(t.chart.series[0].points[23], ((h) as f64, 2500.0));
        assert_eq!(t.chart.series[0].points[0].1, 0.0);
        assert!(tokens(&[], now).is_none());
        assert!(tokens(&[(h - 30 * 3600, 5)], now).is_none());
    }
}
