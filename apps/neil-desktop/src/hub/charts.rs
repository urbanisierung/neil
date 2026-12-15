//! `ChartSource` adapters of the hub views: read storage, call the pure builders in
//! `neil_ui::chart_src`. They run on the loaders' blocking threads; any error gives no charts.
use super::HubCtx;
use neil_ui::chart::{Chart, ChartSource};
use neil_ui::chart_src::{self, Metric};
use serde_json::Value;

fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

pub struct PrStats<'a>(pub &'a HubCtx);
impl ChartSource for PrStats<'_> {
    fn id(&self) -> &str {
        "prs"
    }
    fn label(&self) -> &str {
        "Pull requests"
    }
    fn charts(&self) -> Vec<Chart> {
        let evs = self
            .0
            .db
            .recent_events(
                &[
                    "pr.seen",
                    "pr.merged",
                    "pr.checks_passed",
                    "pr.checks_failed",
                ],
                5000,
            )
            .unwrap_or_default();
        let keys: Vec<String> = evs
            .iter()
            .map(|e| {
                let n = e.data.get("number").and_then(Value::as_u64).unwrap_or(0);
                format!("{}#{n}", e.session_id.as_str())
            })
            .collect();
        let rows: Vec<(i64, &str, &str)> = evs
            .iter()
            .zip(&keys)
            .map(|(e, k)| (e.ts.unix_timestamp(), e.kind.as_str(), k.as_str()))
            .collect();
        chart_src::pr_stats(&rows, now(), 30)
    }
}

pub struct Budget<'a> {
    pub ctx: &'a HubCtx,
    pub rows: &'a [neil_ui::views::ledger::model::UsageRow],
    pub prices: &'a std::collections::BTreeMap<String, neil_core::ledger::prices::Price>,
}
impl ChartSource for Budget<'_> {
    fn id(&self) -> &str {
        "ledger"
    }
    fn label(&self) -> &str {
        "Usage"
    }
    fn charts(&self) -> Vec<Chart> {
        let t = now();
        let hours: Vec<(i64, u64)> = self
            .ctx
            .db
            .usage_hours(None, t - 8 * 86_400, t + 3600)
            .unwrap_or_default()
            .into_iter()
            .filter(|r| !r.model.starts_with("spend:"))
            .map(|r| {
                (
                    r.hour,
                    r.input + r.output + r.cache_write_5m + r.cache_write_1h,
                )
            })
            .collect();
        let cost: Vec<(i64, f64)> = self
            .rows
            .iter()
            .filter_map(|r| {
                let usd = r.usd_actual.or_else(|| {
                    let p = neil_core::ledger::prices::lookup(&r.model, self.prices)?;
                    Some(neil_core::ledger::estimate::estimate_usd(&r.tokens, &p))
                })?;
                let mut it = r.day.splitn(3, '-').map(|p| p.parse::<i32>().ok());
                let (y, m, d) = (it.next()??, it.next()??, it.next()??);
                let date = time::Date::from_calendar_date(
                    y,
                    time::Month::try_from(u8::try_from(m).ok()?).ok()?,
                    u8::try_from(d).ok()?,
                )
                .ok()?;
                Some((date.midnight().assume_utc().unix_timestamp(), usd))
            })
            .collect();
        chart_src::usage(&hours, &cost, self.ctx.cfg.ledger.show_usd, t)
    }
}

pub struct FeedEvents<'a> {
    pub ctx: &'a HubCtx,
    /// Timestamps of the events the Feed loader already read.
    pub ts: Vec<i64>,
}

/// Kinds installed plugins declare for metrics (`<plugin>.metric`).
fn metric_kinds(ctx: &HubCtx) -> Vec<String> {
    let mut v: Vec<String> = super::feed::declared(ctx)
        .into_iter()
        .map(|d| d.kind)
        .filter(|k| k.ends_with(".metric"))
        .collect();
    // Plugin subscriptions of the config count too (their plugin may be absent right now).
    v.extend(
        ctx.cfg
            .subscription
            .iter()
            .filter(|s| s.kind == "plugin" && !s.plugin.is_empty())
            .map(|s| format!("{}.metric", s.plugin)),
    );
    v.sort();
    v.dedup();
    v
}

/// Highest metric event id (part of the Feed's change signature).
pub fn metric_max_id(ctx: &HubCtx) -> i64 {
    let k = metric_kinds(ctx);
    let k: Vec<&str> = k.iter().map(String::as_str).collect();
    ctx.db
        .recent_events(&k, 1)
        .ok()
        .and_then(|e| e.first().map(|e| e.id))
        .unwrap_or(0)
}

/// `{"chart","series","value","ts"?,"unit"?}` plus the poller's `plugin`; bad rows are skipped.
fn parse(e: &neil_core::Event) -> Option<Metric> {
    let d = &e.data;
    let s = |k: &str| d.get(k).and_then(Value::as_str).map(str::to_string);
    let value = d
        .get("value")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())?;
    let plugin = s("plugin").or_else(|| e.kind.strip_suffix(".metric").map(str::to_string))?;
    Some(Metric {
        plugin,
        chart: s("chart").filter(|c| !c.is_empty())?,
        series: s("series").filter(|c| !c.is_empty())?,
        unit: s("unit").unwrap_or_default(),
        ts: d
            .get("ts")
            .and_then(Value::as_i64)
            .unwrap_or_else(|| e.ts.unix_timestamp()),
        value,
    })
}

impl ChartSource for FeedEvents<'_> {
    fn id(&self) -> &str {
        "feed"
    }
    fn label(&self) -> &str {
        "Feed"
    }
    fn charts(&self) -> Vec<Chart> {
        let k = metric_kinds(self.ctx);
        let k: Vec<&str> = k.iter().map(String::as_str).collect();
        let pts: Vec<Metric> = self
            .ctx
            .db
            .recent_events(&k, 5000)
            .unwrap_or_default()
            .iter()
            .filter_map(parse)
            .collect();
        let mut v = vec![chart_src::feed_hourly(&self.ts, now())];
        v.extend(chart_src::metrics(&pts));
        v
    }
}
