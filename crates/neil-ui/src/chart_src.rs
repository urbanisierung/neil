//! Pure chart builders: events and usage rows in, `Chart`s out. No I/O; every chart is
//! downsampled by `chart::prepare`. The app adapters (`ChartSource`) only read storage.
use crate::chart::{Axis, Chart, Kind, prepare};
use std::collections::{BTreeMap, HashMap};

const DAY: i64 = 86_400;
const HOUR: i64 = 3_600;

fn day_of(ts: i64) -> i64 {
    ts.div_euclid(DAY) * DAY
}
fn hour_of(ts: i64) -> i64 {
    ts.div_euclid(HOUR) * HOUR
}

/// PR flow, CI pass rate and time to merge per UTC day over the last `days` days.
/// `events`: (ts, kind, pr key); `pr.seen` marks the opening, the earliest one per PR counts.
pub fn pr_stats(events: &[(i64, &str, &str)], now: i64, days: u32) -> Vec<Chart> {
    let first = day_of(now) - i64::from(days.max(1) - 1) * DAY;
    let mut seen: HashMap<&str, i64> = HashMap::new();
    let mut merged: HashMap<&str, i64> = HashMap::new();
    let mut ci: BTreeMap<i64, (u32, u32)> = BTreeMap::new();
    for &(ts, kind, key) in events {
        match kind {
            "pr.seen" => {
                let e = seen.entry(key).or_insert(ts);
                *e = (*e).min(ts);
            }
            "pr.merged" => {
                let e = merged.entry(key).or_insert(ts);
                *e = (*e).min(ts);
            }
            "pr.checks_passed" | "pr.checks_failed" if day_of(ts) >= first => {
                let c = ci.entry(day_of(ts)).or_default();
                if kind == "pr.checks_passed" {
                    c.0 += 1;
                } else {
                    c.1 += 1;
                }
            }
            _ => {}
        }
    }
    let mut opened: BTreeMap<i64, f64> = BTreeMap::new();
    let mut done: BTreeMap<i64, f64> = BTreeMap::new();
    let mut ttm: BTreeMap<i64, (f64, u32)> = BTreeMap::new();
    for ts in seen.values().filter(|t| day_of(**t) >= first) {
        *opened.entry(day_of(*ts)).or_default() += 1.0;
    }
    for (k, &m) in merged.iter().filter(|(_, t)| day_of(**t) >= first) {
        *done.entry(day_of(m)).or_default() += 1.0;
        if let Some(&s) = seen.get(k).filter(|s| **s <= m) {
            let e = ttm.entry(day_of(m)).or_default();
            e.0 += (m - s) as f64 / 3600.0;
            e.1 += 1;
        }
    }
    let fill = |m: &BTreeMap<i64, f64>| -> Vec<(f64, f64)> {
        (0..i64::from(days.max(1)))
            .map(|i| {
                let d = first + i * DAY;
                (d as f64, m.get(&d).copied().unwrap_or(0.0))
            })
            .collect()
    };
    let rate: Vec<(f64, f64)> = ci
        .iter()
        .map(|(d, (p, f))| (*d as f64, f64::from(*p) / f64::from(p + f) * 100.0))
        .collect();
    let mean: Vec<(f64, f64)> = ttm
        .iter()
        .map(|(d, (h, n))| (*d as f64, h / f64::from(*n)))
        .collect();
    vec![
        Chart::new("prs.flow", "PRs per day", Kind::Bar, Axis::Time, "")
            .series("opened", fill(&opened))
            .series("merged", fill(&done)),
        Chart::new("prs.ci", "CI pass rate", Kind::Line, Axis::Time, "%").series("pass rate", rate),
        Chart::new("prs.ttm", "Time to merge", Kind::Line, Axis::Time, "h").series("hours", mean),
    ]
    .into_iter()
    .map(prepare)
    .collect()
}

/// Tokens per hour (last 7 days, gaps are 0) and cost per day (omitted when empty, or when
/// `show_usd` is off: `[ledger] show_usd = false` hides every dollar figure).
pub fn usage(
    hours: &[(i64, u64)],
    cost_days: &[(i64, f64)],
    show_usd: bool,
    now: i64,
) -> Vec<Chart> {
    let last = hour_of(now);
    let first = last - 7 * 24 * HOUR;
    let mut by: HashMap<i64, f64> = HashMap::new();
    for &(h, t) in hours {
        *by.entry(hour_of(h)).or_default() += t as f64;
    }
    let pts = (0..=7 * 24)
        .map(|i| {
            let h = first + i * HOUR;
            (h as f64, by.get(&h).copied().unwrap_or(0.0))
        })
        .collect();
    let mut v = vec![
        Chart::new(
            "ledger.tokens",
            "Tokens per hour",
            Kind::Area,
            Axis::Time,
            "",
        )
        .series("tokens", pts),
    ];
    if show_usd && !cost_days.is_empty() {
        let mut d: BTreeMap<i64, f64> = BTreeMap::new();
        for &(t, c) in cost_days {
            *d.entry(day_of(t)).or_default() += c;
        }
        let pts = d.into_iter().map(|(t, c)| (t as f64, c)).collect();
        v.push(
            Chart::new("ledger.cost", "Cost per day", Kind::Bar, Axis::Time, "$")
                .series("cost", pts),
        );
    }
    v.into_iter().map(prepare).collect()
}

/// Events per hour over the last 48 hours, zero-filled.
pub fn feed_hourly(ts: &[i64], now: i64) -> Chart {
    let last = hour_of(now);
    let first = last - 47 * HOUR;
    let mut by: HashMap<i64, f64> = HashMap::new();
    for &t in ts {
        *by.entry(hour_of(t)).or_default() += 1.0;
    }
    let pts = (0..48)
        .map(|i| {
            let h = first + i * HOUR;
            (h as f64, by.get(&h).copied().unwrap_or(0.0))
        })
        .collect();
    prepare(
        Chart::new("feed.events", "Events per hour", Kind::Bar, Axis::Time, "")
            .series("events", pts),
    )
}

/// One plugin data point (`<plugin>.metric` event).
#[derive(Clone, Debug, PartialEq)]
pub struct Metric {
    pub plugin: String,
    pub chart: String,
    pub series: String,
    pub unit: String,
    pub ts: i64,
    pub value: f64,
}

/// One line chart per (plugin, chart), one series per series name.
pub fn metrics(points: &[Metric]) -> Vec<Chart> {
    type Group = (String, BTreeMap<String, Vec<(f64, f64)>>);
    let mut g: BTreeMap<(&str, &str), Group> = BTreeMap::new();
    for m in points.iter().filter(|m| m.value.is_finite()) {
        let e = g.entry((&m.plugin, &m.chart)).or_default();
        if e.0.is_empty() {
            e.0.clone_from(&m.unit);
        }
        e.1.entry(m.series.clone())
            .or_default()
            .push((m.ts as f64, m.value));
    }
    g.into_iter()
        .map(|((p, c), (unit, series))| {
            let mut ch = Chart::new(
                format!("plugin.{p}.{c}"),
                format!("{c} ({p})"),
                Kind::Line,
                Axis::Time,
                unit,
            );
            for (name, pts) in series {
                ch = ch.series(name, pts);
            }
            prepare(ch)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 20 * DAY + 5 * HOUR;
    fn vals(c: &Chart, i: usize) -> Vec<f64> {
        c.series[i].points.iter().map(|p| p.1).collect()
    }

    #[test]
    fn pr_flow_counts_per_day_and_ttm_is_mean_hours() {
        let ev = [
            (18 * DAY + 100, "pr.seen", "a#1"),
            (18 * DAY + 200, "pr.seen", "a#1"),
            (19 * DAY, "pr.seen", "a#2"),
            (19 * DAY + 2 * HOUR, "pr.merged", "a#2"),
            (20 * DAY + HOUR, "pr.merged", "a#1"),
            (19 * DAY, "pr.checks_passed", "a#2"),
            (19 * DAY + 5, "pr.checks_passed", "a#2"),
            (19 * DAY + 9, "pr.checks_failed", "a#2"),
        ];
        let c = pr_stats(&ev, NOW, 3);
        assert_eq!(c.len(), 3);
        assert_eq!(vals(&c[0], 0), [1.0, 1.0, 0.0]);
        assert_eq!(vals(&c[0], 1), [0.0, 1.0, 1.0]);
        assert_eq!(c[1].series[0].points.len(), 1);
        assert!((vals(&c[1], 0)[0] - 200.0 / 3.0).abs() < 1e-9);
        // a#2 merged after 2 h (day 19); a#1 after ~24 h (day 20).
        assert_eq!(vals(&c[2], 0).len(), 2);
        assert!((vals(&c[2], 0)[0] - 2.0).abs() < 1e-9);
    }

    #[test]
    fn usage_zero_fills_hours_and_omits_empty_cost() {
        let c = usage(
            &[(NOW - 2 * HOUR, 50), (NOW - 2 * HOUR + 5, 25)],
            &[],
            true,
            NOW,
        );
        assert_eq!(c.len(), 1);
        let v = vals(&c[0], 0);
        assert_eq!(v.len(), 7 * 24 + 1);
        assert_eq!(v.iter().sum::<f64>(), 75.0);
        let c = usage(&[], &[(NOW, 1.5)], true, NOW);
        assert_eq!(c[1].key, "ledger.cost");
        assert_eq!(vals(&c[1], 0), [1.5]);
        // `show_usd = false`: tokens only.
        let c = usage(&[], &[(NOW, 1.5)], false, NOW);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].key, "ledger.tokens");
    }

    #[test]
    fn feed_hourly_is_48_buckets() {
        let c = feed_hourly(&[NOW, NOW + 10, NOW - 100 * HOUR], NOW);
        let v = vals(&c, 0);
        assert_eq!((v.len(), v.iter().sum::<f64>(), v[47]), (48, 2.0, 2.0));
    }

    #[test]
    fn metrics_group_by_plugin_and_chart() {
        let m = |p: &str, c: &str, s: &str, v: f64| Metric {
            plugin: p.into(),
            chart: c.into(),
            series: s.into(),
            unit: "n".into(),
            ts: 5,
            value: v,
        };
        let c = metrics(&[
            m("t", "log levels", "errors", 1.0),
            m("t", "log levels", "warnings", 2.0),
            m("t", "log levels", "errors", f64::NAN),
            m("u", "x", "s", 3.0),
        ]);
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].key, "plugin.t.log levels");
        assert_eq!(c[0].title, "log levels (t)");
        assert_eq!(c[0].series.len(), 2);
        assert_eq!(c[0].unit, "n");
    }
}
