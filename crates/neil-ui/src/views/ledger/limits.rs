//! Plan limits as the Ledger shows them (docs/design/roadmap-next.md §5.3): one line per
//! profile and window (or one spend line on an enterprise login), the reset as a clock time
//! and a countdown, and a forecast that is always labelled an estimate. Pure: no IO, no clock.
//! The numbers come from the server (`get_usage`, `rate_limit_event`); only forecasts are ours.
use neil_core::limits::{
    Forecast, HourBucket, LimitStatus, LiveStatus, Usage, WindowKind, forecast_usage_spend,
    forecast_window,
};

/// Values older than this are shown grey, with their age.
pub const STALE_SECS: i64 = 15 * 60;
/// Amber from here, red from `HOT_PCT`.
pub const WARN_PCT: f64 = 75.0;
pub const HOT_PCT: f64 = 90.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Level {
    #[default]
    Quiet,
    Warn,
    Hot,
    /// Old or unmeasured.
    Grey,
}

impl Level {
    pub fn of(pct: Option<f64>, rejected: bool, stale: bool) -> Level {
        match pct {
            _ if stale => Level::Grey,
            _ if rejected => Level::Hot,
            Some(p) if p >= HOT_PCT => Level::Hot,
            Some(p) if p >= WARN_PCT => Level::Warn,
            Some(_) => Level::Quiet,
            None => Level::Grey,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LimitLine {
    pub profile: String,
    /// `5h`, `7d`, `7d opus`, `7d sonnet`, `spend`.
    pub label: String,
    pub pct: Option<f64>,
    pub level: Level,
    /// `resets 14:20 · in 1h 40m`, or empty.
    pub reset: String,
    /// Server amounts (spend lines) or `rejected`; empty otherwise.
    pub info: String,
    /// `estimate: ...`, or empty when there is too little data.
    pub forecast: String,
    /// Epoch seconds of the reset, for the queue hook and notifications.
    pub resets_at: Option<i64>,
    /// When the forecast says the limit is hit before the reset (epoch s): the window is
    /// "rising". `None` for no forecast, a safe one, or a limit already reached.
    pub reach_at: Option<i64>,
    /// Tokens burned in the current hour (the forecast's burn rate); `None` for no history
    /// and for the spend line.
    pub burn: Option<f64>,
    /// [`Self::reach_at`] as if one more session started now (`forecast_after`), and whether
    /// the history behind it is thick enough to act on. Filled by the app.
    pub reach_after: Option<i64>,
    pub reliable: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LimitsView {
    pub lines: Vec<LimitLine>,
    /// `as of 3 min ago`, empty when nothing is known.
    pub as_of: String,
    pub stale: bool,
    /// Local sessions that used most this hour: `(session id, tokens)`, biggest first, at
    /// most five. Cloud sessions have no local usage and are not listed.
    pub burners: Vec<(String, u64)>,
}

/// What one profile knows. `tokens` / `spend` are hourly burn for the forecasts (may be empty).
pub struct Input<'a> {
    pub profile: &'a str,
    pub usage: &'a Usage,
    pub seen_at: i64,
    pub live: Option<&'a LiveStatus>,
    pub tokens: &'a [HourBucket],
    pub spend: &'a [HourBucket],
}

pub fn window_label(k: WindowKind) -> &'static str {
    match k {
        WindowKind::FiveHour => "5h",
        WindowKind::SevenDay => "7d",
        WindowKind::SevenDayOpus => "7d opus",
        WindowKind::SevenDaySonnet => "7d sonnet",
    }
}

fn local(t: i64, offset: i32) -> i64 {
    t + i64::from(offset)
}

/// `14:05` in the zone `offset` seconds east of UTC.
pub fn clock(t: i64, offset: i32) -> String {
    let s = local(t, offset).rem_euclid(86_400);
    format!("{:02}:{:02}", s / 3600, s % 3600 / 60)
}

/// `Thu 09:00`.
pub fn day_clock(t: i64, offset: i32) -> String {
    const D: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"]; // 1970-01-01
    let days = local(t, offset).div_euclid(86_400);
    format!("{} {}", D[days.rem_euclid(7) as usize], clock(t, offset))
}

/// `1h 40m`, `2d 3h`, `12m`, `<1m`.
pub fn countdown(secs: i64) -> String {
    let s = secs.max(0);
    let (d, h, m) = (s / 86_400, s % 86_400 / 3600, s % 3600 / 60);
    match (d, h, m) {
        (0, 0, 0) => "<1m".into(),
        (0, 0, m) => format!("{m}m"),
        (0, h, m) => format!("{h}h {m}m"),
        (d, h, _) => format!("{d}d {h}h"),
    }
}

pub fn age(secs: i64) -> String {
    match secs.max(0) {
        0..=59 => "just now".into(),
        s @ 60..=3599 => format!("{} min ago", s / 60),
        s @ 3600..=86_399 => format!("{} h ago", s / 3600),
        s => format!("{} d ago", s / 86_400),
    }
}

fn reset_text(k: WindowKind, at: Option<i64>, now: i64, offset: i32) -> String {
    let Some(at) = at else { return String::new() };
    let when = if k == WindowKind::FiveHour {
        clock(at, offset)
    } else {
        day_clock(at, offset)
    };
    if at <= now {
        format!("reset due {when}")
    } else {
        format!("resets {when} · in {}", countdown(at - now))
    }
}

/// The forecast sentence; empty for `NoData`. Always starts with "estimate".
pub fn forecast_text(f: Forecast, what: &str, offset: i32) -> String {
    match f {
        Forecast::NoData => String::new(),
        Forecast::Reached => format!("{what} limit reached"),
        Forecast::Safe {
            projected_pct_at_reset: Some(p),
        } => format!("estimate: about {p:.0}% at the reset"),
        Forecast::Safe {
            projected_pct_at_reset: None,
        } => "estimate: no recent use, safe until the reset".into(),
        Forecast::ReachedAt { at, before_reset_s } => {
            let mut s = format!(
                "estimate: at this rate the {what} limit is reached at {}",
                clock(at, offset)
            );
            if let Some(b) = before_reset_s {
                s.push_str(&format!(", {} before the reset", countdown(b)));
            }
            s
        }
    }
}

fn money(m: neil_core::limits::Money, cur: Option<&str>) -> String {
    let cur = cur.unwrap_or("");
    let unit = if cur == "USD" || cur.is_empty() {
        "$"
    } else {
        ""
    };
    let tail = if unit.is_empty() {
        format!(" {cur}")
    } else {
        String::new()
    };
    format!("{unit}{:.2}{tail}", m.major())
}

pub fn build(inputs: &[Input<'_>], now: i64, offset: i32) -> LimitsView {
    let mut lines = vec![];
    let mut newest: Option<i64> = None;
    for i in inputs {
        let stale = now - i.seen_at > STALE_SECS;
        let rejected_for = |k: Option<WindowKind>| {
            i.live.is_some_and(|l| {
                l.status == LimitStatus::Rejected && (l.window == k || k.is_none())
            })
        };
        let before = lines.len();
        for w in &i.usage.windows {
            let hot = rejected_for(Some(w.kind));
            lines.push(LimitLine {
                profile: i.profile.into(),
                label: window_label(w.kind).into(),
                pct: w.used_pct,
                level: Level::of(w.used_pct, hot, stale),
                reset: reset_text(w.kind, w.resets_at, now, offset),
                info: if hot {
                    "rejected".into()
                } else {
                    String::new()
                },
                forecast: forecast_text(
                    forecast_window(w, i.tokens, now),
                    window_label(w.kind),
                    offset,
                ),
                resets_at: w.resets_at,
                burn: i
                    .tokens
                    .iter()
                    .find(|b| b.hour == now.div_euclid(3600))
                    .map(|b| b.amount),
                reach_at: match forecast_window(w, i.tokens, now) {
                    Forecast::ReachedAt {
                        at,
                        before_reset_s: Some(b),
                    } if b > 0 => Some(at),
                    _ => None,
                },
                reach_after: None,
                reliable: false,
            });
        }
        if let Some(s) = &i.usage.spend {
            let cur = s.currency.as_deref();
            let info = match (s.used, s.limit) {
                (Some(u), Some(l)) => format!("{} of {}", money(u, cur), money(l, cur)),
                (Some(u), None) => format!("{} used", money(u, cur)),
                _ => String::new(),
            };
            let hot = rejected_for(None) || s.severity.as_deref() == Some("error");
            lines.push(LimitLine {
                profile: i.profile.into(),
                label: "spend".into(),
                pct: s.percent,
                level: Level::of(s.percent, hot, stale),
                reset: String::new(),
                info,
                forecast: forecast_text(
                    forecast_usage_spend(i.usage, i.spend, now, None),
                    "spend",
                    offset,
                ),
                resets_at: None,
                reach_at: None,
                burn: None,
                reach_after: None,
                reliable: false,
            });
        }
        // A live signal with no gauge behind it still tells the user something.
        if lines.len() == before
            && let Some(l) = i.live
            && l.status != LimitStatus::Allowed
        {
            let k = l.window;
            lines.push(LimitLine {
                profile: i.profile.into(),
                label: k.map_or(l.limit_type.clone().unwrap_or_default(), |k| {
                    window_label(k).into()
                }),
                pct: None,
                level: if l.status == LimitStatus::Rejected {
                    Level::Hot
                } else {
                    Level::Warn
                },
                reset: reset_text(k.unwrap_or(WindowKind::SevenDay), l.resets_at, now, offset),
                info: l.status_raw.replace('_', " "),
                forecast: String::new(),
                resets_at: l.resets_at,
                reach_at: None,
                burn: None,
                reach_after: None,
                reliable: false,
            });
        }
        if lines.len() > before {
            newest = newest.max(Some(i.seen_at));
        }
    }
    let stale = newest.is_some_and(|t| now - t > STALE_SECS);
    LimitsView {
        as_of: newest
            .map(|t| format!("as of {}", age(now - t)))
            .unwrap_or_default(),
        stale,
        lines,
        burners: vec![],
    }
}

impl LimitsView {
    pub fn is_unknown(&self) -> bool {
        self.lines.is_empty()
    }
    /// Top-bar pill: the tightest line per profile is shown first. Never zero when unknown.
    pub fn pill(&self) -> String {
        if self.is_unknown() {
            return "usage: unknown".into();
        }
        self.lines
            .iter()
            .filter(|l| l.pct.is_some())
            .take(2)
            .map(|l| {
                let when = l
                    .reset
                    .strip_prefix("resets ")
                    .and_then(|r| r.split(" · ").next())
                    .map(|r| format!(" · {r}"))
                    .unwrap_or_default();
                format!("{} {:.0}%{when}", l.label, l.pct.unwrap_or(0.0))
            })
            .collect::<Vec<_>>()
            .join("  ")
    }
    /// One warning line for a limit that is red and fresh (the list's warning row).
    pub fn alert(&self) -> Option<String> {
        if self.stale {
            return None;
        }
        let l = self.lines.iter().find(|l| l.level == Level::Hot)?;
        let tail = if l.reset.is_empty() {
            String::new()
        } else {
            format!(" · {}", l.reset)
        };
        Some(format!(
            "{} {} limit is nearly or fully used{tail}",
            l.profile, l.label
        ))
    }
    /// What to do when there is no data (one line, how to get it).
    pub const UNKNOWN_HINT: &'static str =
        "Neil reads limits from the Claude CLI. Sign in with `claude`, then run `neil usage`.";

    /// Plain lines for the detail pane and `neil usage`.
    pub fn text(&self) -> Vec<String> {
        if self.is_unknown() {
            return vec!["usage: unknown".into(), Self::UNKNOWN_HINT.into()];
        }
        let multi = self
            .lines
            .iter()
            .any(|l| l.profile != self.lines[0].profile);
        let mut out = vec![];
        for l in &self.lines {
            let who = if multi {
                format!("{} ", l.profile)
            } else {
                String::new()
            };
            let pct = l.pct.map_or("  ?".to_string(), |p| format!("{p:>3.0}%"));
            let mut s = format!("{who}{:<9}{} {pct}", l.label, bar(l.pct));
            for part in [&l.info, &l.reset] {
                if !part.is_empty() {
                    s.push_str(" · ");
                    s.push_str(part);
                }
            }
            out.push(s);
            if !l.forecast.is_empty() {
                out.push(format!("    {}", l.forecast));
            }
        }
        let mut foot = self.as_of.clone();
        if self.stale {
            foot.push_str(" (old, may have changed)");
        }
        out.push(foot);
        out
    }
}

/// The usage strip on the right of the lanes status line (docs/design/tui/11-strategy-r2.md
/// S1): words and glyphs carry the state, the colour repeats it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Strip {
    pub text: String,
    pub level: Level,
}

/// Columns below which the strip is not drawn at all.
pub const STRIP_MIN_COLS: u16 = 60;

fn strip_part(l: &LimitLine, offset: i32, wide: bool) -> String {
    let p = l.pct.map_or(0.0, |p| p);
    let bang = if p >= HOT_PCT || l.level == Level::Hot {
        "!"
    } else {
        ""
    };
    let mut s = format!("{} {}{:.0}%", l.label, bang, p);
    match (l.reach_at, l.resets_at, wide) {
        (Some(at), _, true) => s.push_str(&format!(" ▲ limit {}", clock(at, offset))),
        (Some(_), Some(r), false) => s.push_str(&format!("▲ →{}", clock(r, offset))),
        (Some(at), None, false) => s.push_str(&format!("▲ →{}", clock(at, offset))),
        (None, Some(r), false) if l.label == "5h" => s.push_str(&format!(" →{}", clock(r, offset))),
        _ => {}
    }
    s
}

/// The strip for `v` in at most `width` cells; empty when nothing fits. Unknown data reads
/// `usage: unknown` (never `0 %`); old data (`v.stale`) ends in the grey word `old`.
/// Wide: `5h 62% ▲ limit 13:05 · 7d 31%`. Narrow: `5h 62% →13:05`.
pub fn strip_text(v: &LimitsView, offset: i32, width: usize) -> Strip {
    let fit = |s: String, level| {
        let n = s.chars().count();
        if n <= width {
            Strip { text: s, level }
        } else {
            Strip::default()
        }
    };
    let lines: Vec<&LimitLine> = ["5h", "7d"]
        .into_iter()
        .filter_map(|w| v.lines.iter().find(|l| l.label == w && l.pct.is_some()))
        .collect();
    if lines.is_empty() {
        return fit("usage: unknown".into(), Level::Grey);
    }
    let level = if v.stale {
        Level::Grey
    } else {
        lines
            .iter()
            .map(|l| l.level)
            .max_by_key(|l| match l {
                Level::Hot => 3,
                Level::Warn => 2,
                Level::Quiet => 1,
                Level::Grey => 0,
            })
            .unwrap_or_default()
    };
    let old = if v.stale { " old" } else { "" };
    for wide in [true, false] {
        let s = lines
            .iter()
            .map(|l| strip_part(l, offset, wide))
            .collect::<Vec<_>>()
            .join(" · ");
        let r = fit(format!("{s}{old}"), level);
        if !r.text.is_empty() {
            return r;
        }
    }
    // Last resort: the first window only.
    fit(
        format!("{}{old}", strip_part(lines[0], offset, false)),
        level,
    )
}

/// `[######----]`, ten cells.
pub fn bar(pct: Option<f64>) -> String {
    let Some(p) = pct else {
        return "[----------]".into();
    };
    let n = ((p.clamp(0.0, 100.0) / 10.0).round() as usize).min(10);
    format!("[{}{}]", "#".repeat(n), "-".repeat(10 - n))
}

#[cfg(test)]
mod strip_tests {
    use super::*;

    fn line(label: &str, pct: f64, reset: i64, reach: Option<i64>) -> LimitLine {
        LimitLine {
            profile: "default".into(),
            label: label.into(),
            pct: Some(pct),
            level: Level::of(Some(pct), false, false),
            resets_at: Some(reset),
            reach_at: reach,
            ..Default::default()
        }
    }
    // 13:05 and 15:00 UTC on some day.
    const T1305: i64 = 13 * 3600 + 5 * 60;
    const T1500: i64 = 15 * 3600;

    fn view(lines: Vec<LimitLine>, stale: bool) -> LimitsView {
        LimitsView {
            lines,
            as_of: String::new(),
            stale,
            burners: vec![],
        }
    }

    #[test]
    fn wide_normal_rising_and_hot() {
        let n = view(
            vec![line("5h", 62.0, T1500, None), line("7d", 31.0, 9, None)],
            false,
        );
        assert_eq!(strip_text(&n, 0, 80).text, "5h 62% · 7d 31%");
        let r = view(
            vec![
                line("5h", 62.0, T1500, Some(T1305)),
                line("7d", 31.0, 9, None),
            ],
            false,
        );
        let s = strip_text(&r, 0, 80);
        assert_eq!(s.text, "5h 62% ▲ limit 13:05 · 7d 31%");
        assert_eq!(s.level, Level::Quiet);
        let h = view(vec![line("5h", 92.0, T1500, None)], false);
        let s = strip_text(&h, 0, 80);
        assert_eq!(s.text, "5h !92%");
        assert_eq!(s.level, Level::Hot);
    }

    #[test]
    fn narrow_shows_the_reset() {
        let r = view(vec![line("5h", 62.0, T1500, Some(T1305))], false);
        assert_eq!(strip_text(&r, 0, 15).text, "5h 62%▲ →15:00");
        let n = view(
            vec![line("5h", 62.0, T1500, None), line("7d", 31.0, 9, None)],
            false,
        );
        assert_eq!(strip_text(&n, 0, 20).text, "5h 62% · 7d 31%");
        assert_eq!(strip_text(&n, 0, 14).text, "5h 62% →15:00");
        assert_eq!(strip_text(&n, 0, 3).text, "");
    }

    #[test]
    fn unknown_is_a_word_and_stale_is_old() {
        let u = strip_text(&LimitsView::default(), 0, 40);
        assert_eq!(u.text, "usage: unknown");
        assert!(!u.text.contains('%'));
        let st = view(vec![line("5h", 62.0, T1500, None)], true);
        let s = strip_text(&st, 0, 40);
        assert_eq!(s.text, "5h 62% old");
        assert_eq!(s.level, Level::Grey);
        // A limit with no percent is not a measurement.
        let none = view(
            vec![LimitLine {
                label: "5h".into(),
                ..Default::default()
            }],
            false,
        );
        assert_eq!(strip_text(&none, 0, 40).text, "usage: unknown");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_core::limits::{Money, Spend, Window, parse_usage};

    const NOW: i64 = 1_796_300_000; // Thu 2026-12-03 ~12:13 UTC

    fn win(k: WindowKind, pct: f64, reset: i64) -> Window {
        Window {
            kind: k,
            used_pct: Some(pct),
            resets_at: Some(reset),
        }
    }
    fn inp<'a>(u: &'a Usage, seen: i64, tokens: &'a [HourBucket]) -> Input<'a> {
        Input {
            profile: "work",
            usage: u,
            seen_at: seen,
            live: None,
            tokens,
            spend: &[],
        }
    }

    #[test]
    fn unknown_when_empty() {
        let u = parse_usage("{}");
        let v = build(&[inp(&u, NOW, &[])], NOW, 0);
        assert!(v.is_unknown());
        assert_eq!(v.pill(), "usage: unknown");
        assert_eq!(v.text().len(), 2);
    }

    #[test]
    fn levels_and_pill() {
        let u = Usage {
            available: true,
            windows: vec![
                win(WindowKind::FiveHour, 62.0, NOW + 6000),
                win(WindowKind::SevenDay, 91.0, NOW + 86_400),
            ],
            ..Default::default()
        };
        let v = build(&[inp(&u, NOW - 60, &[])], NOW, 0);
        assert_eq!(v.lines[0].level, Level::Quiet);
        assert_eq!(v.lines[1].level, Level::Hot);
        assert!(v.pill().starts_with("5h 62% · "), "{}", v.pill());
        assert_eq!(v.as_of, "as of 1 min ago");
        assert!(
            v.lines[0].reset.contains("in 1h 40m"),
            "{}",
            v.lines[0].reset
        );
    }

    #[test]
    fn stale_goes_grey() {
        let u = Usage {
            windows: vec![win(WindowKind::FiveHour, 95.0, NOW + 10)],
            ..Default::default()
        };
        let v = build(&[inp(&u, NOW - 3600, &[])], NOW, 0);
        assert_eq!(v.lines[0].level, Level::Grey);
        assert!(v.stale);
        assert!(v.text().last().unwrap().contains("old"));
    }

    #[test]
    fn enterprise_spend_line() {
        let u = parse_usage(include_str!(
            "../../../../neil-core/src/ledger/fixtures/get_usage_enterprise.json"
        ));
        let v = build(&[inp(&u, NOW, &[])], NOW, 0);
        assert_eq!(v.lines.len(), 1);
        assert_eq!(v.lines[0].label, "spend");
        assert_eq!(v.lines[0].pct, Some(42.5));
        assert!(
            v.lines[0].info.starts_with("$42.50 of "),
            "{}",
            v.lines[0].info
        );
        assert!(v.pill().starts_with("spend 4"), "{}", v.pill());
    }

    #[test]
    fn forecast_is_labelled_and_needs_history() {
        let reset = NOW + 4 * 3600;
        let u = Usage {
            windows: vec![win(WindowKind::FiveHour, 50.0, reset)],
            ..Default::default()
        };
        // no history: no forecast
        assert!(
            build(&[inp(&u, NOW, &[])], NOW, 0).lines[0]
                .forecast
                .is_empty()
        );
        let h = NOW.div_euclid(3600);
        let hist = [
            HourBucket {
                hour: h - 1,
                amount: 500.0,
            },
            HourBucket {
                hour: h,
                amount: 500.0,
            },
        ];
        let f = &build(&[inp(&u, NOW, &hist)], NOW, 0).lines[0].forecast;
        assert!(f.starts_with("estimate"), "{f}");
    }

    #[test]
    fn rejected_live_signal_is_hot_without_gauge() {
        let live = neil_core::limits::parse_rate_limit_event(
            r#"{"type":"rate_limit_event","rate_limit_info":{"status":"rejected","rateLimitType":"five_hour","resetsAt":1796303600}}"#,
        )
        .unwrap();
        let u = Usage::default();
        let mut i = inp(&u, NOW, &[]);
        i.live = Some(&live);
        let v = build(&[i], NOW, 0);
        assert_eq!(v.lines[0].level, Level::Hot);
        assert_eq!(v.lines[0].label, "5h");
        assert!(v.lines[0].reset.contains("in 1h"));
    }

    #[test]
    fn time_helpers() {
        assert_eq!(countdown(0), "<1m");
        assert_eq!(countdown(100 * 60), "1h 40m");
        assert_eq!(countdown(3 * 86_400 + 4000), "3d 1h");
        assert_eq!(day_clock(0, 0), "Thu 00:00");
        assert_eq!(clock(3600 * 9, 3600), "10:00");
        assert_eq!(bar(Some(62.0)), "[######----]");
    }

    #[test]
    fn alert_only_when_fresh_and_hot() {
        let u = Usage {
            windows: vec![win(WindowKind::FiveHour, 95.0, NOW + 600)],
            ..Default::default()
        };
        let v = build(&[inp(&u, NOW, &[])], NOW, 0);
        assert!(v.alert().unwrap().contains("5h"));
        assert!(build(&[inp(&u, NOW - 9999, &[])], NOW, 0).alert().is_none());
    }

    #[test]
    fn money_non_usd() {
        let m = Money {
            amount_minor: 1234,
            exponent: 2,
        };
        assert_eq!(money(m, Some("EUR")), "12.34 EUR");
        let _ = Spend {
            percent: None,
            severity: None,
            enabled: None,
            currency: None,
            used: None,
            limit: None,
        };
    }
}
