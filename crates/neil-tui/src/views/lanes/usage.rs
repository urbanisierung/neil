//! Usage in the lanes (docs/design/tui/11-strategy-r3-plan.md §2.1): the strip on the right
//! of the status line, the `%` card in Details, the preflight line under the start forms and
//! the words of a start the forecast holds back.
//!
//! The data is the Ledger's `LimitsView`, read through the hub's loader on a blocking job at
//! most once per [`READ_EVERY`] seconds and only when the snapshot loads: this module has no
//! timer, no thread and no process of its own (a test reads the source to keep it so). The
//! 20 s poller of the app stays the only reader of the database. Nothing here blocks the
//! loop; no data never shows `0 %`.

use super::{Msg, root};
use crate::App;
use neil_ui::registry::ViewId;
use neil_ui::views::ledger::limits::{self, Level, LimitLine, LimitsView, Strip};
use std::sync::Arc;

/// Seconds between two reads of the limits (the poller's own period).
pub const READ_EVERY: i64 = 20;

#[derive(Debug, Default)]
pub struct State {
    /// The last read, and when (`Snapshot::now`).
    pub view: Option<Arc<LimitsView>>,
    pub read_at: i64,
    /// A read is under way.
    pub busy: bool,
    /// `%`: Details shows the usage card.
    pub card: bool,
}

/// Asks for a read when the last one is older than [`READ_EVERY`]. Called when the
/// snapshot loads; nothing here waits.
pub fn refresh(app: &mut App) {
    let s = &app.lanes.usage;
    let now = app.home.snap.now;
    if !app.lanes.on || s.busy || (s.view.is_some() && now - s.read_at < READ_EVERY) {
        return;
    }
    let Some(j) = app.jobs.as_ref() else {
        return;
    };
    app.lanes.usage.busy = true;
    j.spawn_blocking(move |h| {
        let v = h
            .hub
            .as_ref()
            .and_then(|x| (x.load)(ViewId::Ledger))
            .and_then(|d| match d {
                neil_ui::views::ViewData::Ledger(d) => Some(Arc::new(d.limits)),
                _ => None,
            });
        root(Msg::UsageRead(v))
    });
}

/// A read came back (`None`: the app has no hub; the strip then says `unknown`).
pub fn got(app: &mut App, v: Option<Arc<LimitsView>>) {
    let s = &mut app.lanes.usage;
    s.busy = false;
    s.read_at = app.home.snap.now;
    s.view = Some(v.unwrap_or_default());
}

/// `%`: the usage card opens in Details, or closes.
pub fn toggle(app: &mut App) {
    let s = &mut app.lanes.usage;
    s.card = !s.card;
}

/// The lines of the active profile, else all (as the usage pill does).
fn mine<'a>(v: &'a LimitsView, profile: &str) -> Vec<&'a LimitLine> {
    let own: Vec<_> = v.lines.iter().filter(|l| l.profile == profile).collect();
    if own.iter().any(|l| l.pct.is_some()) {
        own
    } else {
        v.lines.iter().collect()
    }
}

fn scoped(v: &LimitsView, profile: &str) -> LimitsView {
    LimitsView {
        lines: mine(v, profile).into_iter().cloned().collect(),
        ..v.clone()
    }
}

/// The strip for `cols` columns, `None` while nothing was read yet or under
/// [`limits::STRIP_MIN_COLS`].
pub fn strip(app: &App, cols: u16) -> Option<Strip> {
    if cols < limits::STRIP_MIN_COLS {
        return None;
    }
    let v = app.lanes.usage.view.as_ref()?;
    // At most a third of the row, so the keys keep the rest.
    let s = limits::strip_text(&scoped(v, &app.host.st.profile), 0, usize::from(cols) / 3);
    (!s.text.is_empty()).then_some(s)
}

/// The class of a strip's text: words and glyphs carry the state, the colour repeats it.
pub fn class(level: Level) -> &'static str {
    match level {
        Level::Hot => "text-danger truncate shrink-0",
        Level::Warn => "text-warning truncate shrink-0",
        Level::Quiet => "text-muted truncate shrink-0",
        Level::Grey => "text-muted truncate shrink-0",
    }
}

// ---- the card ----

/// One line of the usage card; the view draws them with its own helpers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CardLine {
    Title(String),
    Muted(String),
    Fact(String, String),
    Gap,
}

/// `12.3k`, `1.2M`, `850`.
pub fn tokens(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=999_999 => format!("{:.1}k", n as f64 / 1e3),
        _ => format!("{:.1}M", n as f64 / 1e6),
    }
}

/// The card: each window with percent, reset, forecast and burn, then the five sessions that
/// used most this hour (local only). `title` names a session id.
pub fn card_lines(
    v: Option<&LimitsView>,
    profile: &str,
    offset: i32,
    title: &dyn Fn(&str) -> Option<String>,
) -> Vec<CardLine> {
    use CardLine::*;
    let mut out = vec![Title("Usage".into())];
    let Some(v) = v else {
        out.push(Muted("Reading…".into()));
        return out;
    };
    let lines = mine(v, profile);
    if lines.iter().all(|l| l.pct.is_none()) {
        out.push(Muted("usage: unknown".into()));
        out.push(Muted(LimitsView::UNKNOWN_HINT.into()));
        return out;
    }
    out.push(Muted(match (v.as_of.is_empty(), v.stale) {
        (true, _) => String::new(),
        (false, true) => format!("{} (old, may have changed)", v.as_of),
        (false, false) => v.as_of.clone(),
    }));
    out.push(Gap);
    let mut burn_shown = false;
    for l in lines {
        let pct = l.pct.map_or("unknown".to_string(), |p| format!("{p:.0}%"));
        let mut s = pct;
        for part in [&l.info, &l.reset] {
            if !part.is_empty() {
                s.push_str(" · ");
                s.push_str(part);
            }
        }
        out.push(Fact(l.label.clone(), s));
        if !l.forecast.is_empty() {
            out.push(Muted(format!("  {}", l.forecast)));
        } else if l.pct.is_some() && l.label != "spend" {
            out.push(Muted("  no estimate: too little history".into()));
        }
        // One burn for the profile (every window reads the same hour).
        if let Some(b) = l.burn.filter(|_| !burn_shown) {
            burn_shown = true;
            out.push(Fact(
                "  burn".into(),
                format!("{} tokens this hour", tokens(b.max(0.0) as u64)),
            ));
        }
        if let Some(at) = l.reach_after.filter(|_| l.reliable) {
            out.push(Muted(format!(
                "  one more session: limit about {}",
                limits::clock(at, offset)
            )));
        }
    }
    out.push(Gap);
    out.push(Muted("Most use this hour (local sessions)".into()));
    if v.burners.is_empty() {
        out.push(Muted("  none; cloud sessions are unknown".into()));
    }
    for (id, t) in v.burners.iter().take(5) {
        let name = title(id).unwrap_or_else(|| "session gone".into());
        out.push(Fact(format!("  {}", tokens(*t)), name));
    }
    out
}

// ---- preflight ----

/// The text of the line under a start form, from the data and the clock; `None` when the
/// forecast is not reliable or one more session would not reach the limit before the reset.
pub fn preflight_of(v: &LimitsView, profile: &str, offset: i32) -> Option<String> {
    if v.stale {
        return None;
    }
    let l = mine(v, profile)
        .into_iter()
        .filter(|l| l.reliable && l.reach_after.is_some())
        .min_by_key(|l| l.reach_after)?;
    let at = l.reach_after?;
    let was = match l.reach_at {
        Some(t) => format!("now {}", limits::clock(t, offset)),
        None => "now safe".into(),
    };
    Some(format!(
        "after start: {} limit about {} ({was})",
        l.label,
        limits::clock(at, offset)
    ))
}

/// The one line the start forms (`a l`, `a c`, `a q`) show under the form, or `None`.
pub fn preflight_line(app: &App) -> Option<String> {
    let v = app.lanes.usage.view.as_ref()?;
    preflight_of(v, &app.host.st.profile, 0)
}

// ---- held starts ----

/// Why queued work of this profile waits, in words: `limit reached`, or `limit forecast`
/// when `limits.hold_queue_on_forecast` is on and a window's reliable forecast reaches the
/// limit before its reset. `None`: nothing holds it.
pub fn held_why(v: &LimitsView, profile: &str, hold_on_forecast: bool) -> Option<&'static str> {
    let lines = mine(v, profile);
    if lines
        .iter()
        .any(|l| l.level == Level::Hot && l.pct.is_some_and(|p| p >= 100.0))
    {
        return Some("limit reached");
    }
    (hold_on_forecast && !v.stale && lines.iter().any(|l| l.reliable && l.reach_at.is_some()))
        .then_some("limit forecast")
}

/// The words of a queued session's state: `queued: limit forecast`, or plain `queued`.
pub fn queued_word(app: &App) -> String {
    let why = app.lanes.usage.view.as_ref().and_then(|v| {
        held_why(
            v,
            &app.host.st.profile,
            app.host.cfg.limits.hold_queue_on_forecast,
        )
    });
    match why {
        Some(w) => format!("queued: {w}"),
        None => "queued".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(label: &str, pct: f64) -> LimitLine {
        LimitLine {
            profile: "default".into(),
            label: label.into(),
            pct: Some(pct),
            level: Level::of(Some(pct), false, false),
            resets_at: Some(15 * 3600),
            ..Default::default()
        }
    }
    fn view(lines: Vec<LimitLine>) -> LimitsView {
        LimitsView {
            lines,
            ..Default::default()
        }
    }

    #[test]
    fn tokens_read_short() {
        assert_eq!(tokens(850), "850");
        assert_eq!(tokens(12_340), "12.3k");
        assert_eq!(tokens(1_200_000), "1.2M");
    }

    #[test]
    fn preflight_needs_a_reliable_forecast() {
        let mut l = line("5h", 62.0);
        l.reach_at = Some(13 * 3600 + 300);
        l.reach_after = Some(12 * 3600 + 2400);
        let v = view(vec![l.clone()]);
        // Not reliable: nothing is said.
        assert_eq!(preflight_of(&v, "default", 0), None);
        l.reliable = true;
        let v = view(vec![l.clone()]);
        assert_eq!(
            preflight_of(&v, "default", 0).as_deref(),
            Some("after start: 5h limit about 12:40 (now 13:05)")
        );
        // Safe today, reached after one more session.
        l.reach_at = None;
        let v = view(vec![l.clone()]);
        assert!(
            preflight_of(&v, "default", 0)
                .unwrap()
                .ends_with("(now safe)")
        );
        // Old data says nothing.
        let mut v = view(vec![l]);
        v.stale = true;
        assert_eq!(preflight_of(&v, "default", 0), None);
    }

    #[test]
    fn held_words() {
        let mut l = line("5h", 62.0);
        assert_eq!(held_why(&view(vec![l.clone()]), "default", true), None);
        l.reliable = true;
        l.reach_at = Some(13 * 3600);
        let v = view(vec![l.clone()]);
        assert_eq!(held_why(&v, "default", true), Some("limit forecast"));
        assert_eq!(held_why(&v, "default", false), None, "switched off");
        // A thin history never holds.
        l.reliable = false;
        assert_eq!(held_why(&view(vec![l]), "default", true), None);
        let full = view(vec![line("5h", 100.0)]);
        assert_eq!(held_why(&full, "default", false), Some("limit reached"));
    }

    #[test]
    fn card_says_unknown_never_zero() {
        let name = |_: &str| None;
        let c = card_lines(Some(&LimitsView::default()), "default", 0, &name);
        assert!(c.contains(&CardLine::Muted("usage: unknown".into())));
        assert!(!format!("{c:?}").contains("0%"));
        let c = card_lines(None, "default", 0, &name);
        assert_eq!(c[1], CardLine::Muted("Reading…".into()));
    }

    #[test]
    fn card_lists_windows_forecast_burn_and_burners() {
        let mut l = line("5h", 62.0);
        l.reset = "resets 15:00 · in 1h 40m".into();
        l.forecast = "estimate: about 70% at the reset".into();
        l.burn = Some(12_340.0);
        let mut v = view(vec![l, line("7d", 31.0)]);
        v.burners = vec![("s1".into(), 9_000), ("s2".into(), 400)];
        let name = |id: &str| (id == "s1").then(|| "Fix flaky upload test".to_string());
        let c = card_lines(Some(&v), "default", 0, &name);
        let has = |l: CardLine| assert!(c.contains(&l), "{c:#?}");
        has(CardLine::Fact(
            "5h".into(),
            "62% · resets 15:00 · in 1h 40m".into(),
        ));
        has(CardLine::Muted("  estimate: about 70% at the reset".into()));
        has(CardLine::Fact(
            "  burn".into(),
            "12.3k tokens this hour".into(),
        ));
        has(CardLine::Muted("  no estimate: too little history".into()));
        has(CardLine::Fact(
            "  9.0k".into(),
            "Fix flaky upload test".into(),
        ));
        has(CardLine::Fact("  400".into(), "session gone".into()));
    }

    /// No new process, thread or timer: the 20 s poller stays the only reader.
    #[test]
    fn this_file_starts_nothing() {
        let src = include_str!("usage.rs");
        let code = src.split("#[cfg(test)]").next().unwrap();
        for bad in [
            "std::thread",
            "tokio::spawn",
            "tokio::time",
            "Command::new",
            "interval(",
            "sleep(",
            "std::process",
        ] {
            assert!(!code.contains(bad), "usage.rs must not use {bad}");
        }
    }
}
