//! Plan limits: lenient parsers for `get_usage` and `rate_limit_event`, and a pace estimator.
//! The upstream API is experimental: every field is optional and unknown keys are ignored.
use serde_json::Value;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

/// A limit window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WindowKind {
    FiveHour,
    SevenDay,
    SevenDayOpus,
    SevenDaySonnet,
}

impl WindowKind {
    pub const ALL: [WindowKind; 4] = [
        Self::FiveHour,
        Self::SevenDay,
        Self::SevenDayOpus,
        Self::SevenDaySonnet,
    ];
    pub fn key(self) -> &'static str {
        match self {
            Self::FiveHour => "five_hour",
            Self::SevenDay => "seven_day",
            Self::SevenDayOpus => "seven_day_opus",
            Self::SevenDaySonnet => "seven_day_sonnet",
        }
    }
    pub fn from_key(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.key() == s)
    }
    /// Window length in hours.
    pub fn hours(self) -> i64 {
        if self == Self::FiveHour { 5 } else { 168 }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    pub kind: WindowKind,
    /// 0..=100 (may exceed 100).
    pub used_pct: Option<f64>,
    /// Epoch seconds.
    pub resets_at: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Money {
    pub amount_minor: i64,
    pub exponent: u32,
}
impl Money {
    pub fn major(self) -> f64 {
        self.amount_minor as f64 / 10f64.powi(self.exponent as i32)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Spend {
    pub percent: Option<f64>,
    pub severity: Option<String>,
    pub enabled: Option<bool>,
    pub currency: Option<String>,
    pub used: Option<Money>,
    pub limit: Option<Money>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExtraUsage {
    pub is_enabled: Option<bool>,
    pub monthly_limit: Option<f64>,
    pub used_credits: Option<f64>,
    pub utilization: Option<f64>,
    pub spend_limit_reached: Option<bool>,
    pub currency: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SessionTotals {
    pub total_cost_usd: Option<f64>,
    pub total_duration_ms: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Usage {
    pub available: bool,
    pub subscription_type: Option<String>,
    pub windows: Vec<Window>,
    pub spend: Option<Spend>,
    pub extra_usage: Option<ExtraUsage>,
    pub session: Option<SessionTotals>,
}

impl Usage {
    pub fn window(&self, k: WindowKind) -> Option<&Window> {
        self.windows.iter().find(|w| w.kind == k)
    }
    /// True when nothing usable (no window, no spend) came back.
    pub fn is_empty(&self) -> bool {
        self.windows.is_empty() && self.spend.is_none() && self.extra_usage.is_none()
    }
}

fn num(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}
fn text(v: &Value) -> Option<String> {
    v.as_str().map(str::to_owned)
}
/// Epoch seconds from a number (seconds, or ms when huge) or an RFC 3339 string.
fn epoch(v: &Value) -> Option<i64> {
    if let Some(n) = v.as_f64() {
        let n = n as i64;
        return Some(if n > 100_000_000_000 { n / 1000 } else { n });
    }
    let s = v.as_str()?;
    OffsetDateTime::parse(s, &Rfc3339)
        .ok()
        .map(|t| t.unix_timestamp())
        .or_else(|| s.parse().ok())
}
fn money(v: &Value) -> Option<Money> {
    Some(Money {
        amount_minor: v.get("amount_minor")?.as_i64()?,
        exponent: v.get("exponent").and_then(Value::as_u64).unwrap_or(2) as u32,
    })
}

fn window(kind: WindowKind, v: &Value) -> Option<Window> {
    if !v.is_object() {
        return None;
    }
    let used_pct = ["utilization", "used_percentage", "percent"]
        .iter()
        .find_map(|k| v.get(*k).and_then(num));
    let resets_at = ["resets_at", "resetsAt"]
        .iter()
        .find_map(|k| v.get(*k).and_then(epoch));
    (used_pct.is_some() || resets_at.is_some()).then_some(Window {
        kind,
        used_pct,
        resets_at,
    })
}

/// Parse a `get_usage` answer (the whole response object or its inner `response`). Never fails
/// on shape: bad JSON gives an empty, unavailable `Usage`.
pub fn parse_usage(json: &str) -> Usage {
    serde_json::from_str::<Value>(json)
        .map(|v| usage_from_value(&v))
        .unwrap_or_default()
}

pub fn usage_from_value(v: &Value) -> Usage {
    let v = v.get("response").filter(|r| r.is_object()).unwrap_or(v);
    let rl = v.get("rate_limits").unwrap_or(&Value::Null);
    let windows = WindowKind::ALL
        .into_iter()
        .filter_map(|k| window(k, rl.get(k.key())?))
        .collect();
    let spend = rl.get("spend").filter(|s| s.is_object()).map(|s| Spend {
        percent: s.get("percent").and_then(num),
        severity: s.get("severity").and_then(text),
        enabled: s.get("enabled").and_then(Value::as_bool),
        currency: s
            .pointer("/used/currency")
            .or_else(|| s.pointer("/limit/currency"))
            .and_then(text),
        used: s.get("used").and_then(money),
        limit: s.get("limit").and_then(money),
    });
    let extra_usage = rl
        .get("extra_usage")
        .filter(|s| s.is_object())
        .map(|e| ExtraUsage {
            is_enabled: e.get("is_enabled").and_then(Value::as_bool),
            monthly_limit: e.get("monthly_limit").and_then(num),
            used_credits: e.get("used_credits").and_then(num),
            utilization: e.get("utilization").and_then(num),
            spend_limit_reached: e.get("spend_limit_reached").and_then(Value::as_bool),
            currency: e.get("currency").and_then(text),
        });
    let session = v
        .get("session")
        .filter(|s| s.is_object())
        .map(|s| SessionTotals {
            total_cost_usd: s.get("total_cost_usd").and_then(num),
            total_duration_ms: s.get("total_duration_ms").and_then(Value::as_u64),
        });
    Usage {
        available: v
            .get("rate_limits_available")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        subscription_type: v.get("subscription_type").and_then(text),
        windows,
        spend,
        extra_usage,
        session,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitStatus {
    Allowed,
    AllowedWarning,
    Rejected,
    Unknown,
}

/// Live state from a `rate_limit_event` stream line. No utilization is carried.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveStatus {
    pub status: LimitStatus,
    pub status_raw: String,
    /// Raw type, e.g. "seven_day", "overage".
    pub limit_type: Option<String>,
    pub window: Option<WindowKind>,
    pub resets_at: Option<i64>,
    pub using_overage: bool,
    pub overage_status: Option<String>,
    pub overage_resets_at: Option<i64>,
}

/// Parse one stream line; `None` when it is not a `rate_limit_event`.
pub fn parse_rate_limit_event(line: &str) -> Option<LiveStatus> {
    let v: Value = serde_json::from_str(line).ok()?;
    if v.get("type").and_then(Value::as_str) != Some("rate_limit_event") {
        return None;
    }
    let i = v.get("rate_limit_info")?;
    let raw = i.get("status").and_then(text).unwrap_or_default();
    let status = match raw.as_str() {
        "allowed" => LimitStatus::Allowed,
        "allowed_warning" => LimitStatus::AllowedWarning,
        "rejected" => LimitStatus::Rejected,
        _ => LimitStatus::Unknown,
    };
    let limit_type = i.get("rateLimitType").and_then(text);
    Some(LiveStatus {
        status,
        status_raw: raw,
        window: limit_type.as_deref().and_then(WindowKind::from_key),
        limit_type,
        resets_at: i.get("resetsAt").and_then(epoch),
        using_overage: ["isUsingOverage", "overageInUse"]
            .iter()
            .any(|k| i.get(*k).and_then(Value::as_bool) == Some(true)),
        overage_status: i.get("overageStatus").and_then(text),
        overage_resets_at: i.get("overageResetsAt").and_then(epoch),
    })
}

// ---- estimator ----

/// Usage in one hour (`hour` = epoch seconds / 3600). `amount` is tokens, or spend in minor units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HourBucket {
    pub hour: i64,
    pub amount: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Forecast {
    /// Too little data to say.
    NoData,
    /// Already at or over the limit.
    Reached,
    /// No burn recently, or the limit is not reached before the reset.
    Safe { projected_pct_at_reset: Option<f64> },
    /// Limit reached at `at` (epoch s); `before_reset_s` is None when the reset time is unknown.
    ReachedAt {
        at: i64,
        before_reset_s: Option<i64>,
    },
}

/// Hours of recent history that set the burn rate.
pub const BURN_HOURS: i64 = 1;

fn sum_range(h: &[HourBucket], from: i64, to: i64) -> f64 {
    h.iter()
        .filter(|b| b.hour >= from && b.hour < to)
        .map(|b| b.amount)
        .sum()
}

/// Core: remaining headroom `left` (same unit as `rate`), burn `rate` per hour.
fn project(
    now: i64,
    left: f64,
    rate: f64,
    resets_at: Option<i64>,
    used: f64,
    cap: f64,
) -> Forecast {
    if left <= 0.0 {
        return Forecast::Reached;
    }
    if rate <= 0.0 {
        return Forecast::Safe {
            projected_pct_at_reset: None,
        };
    }
    let at = now + (left / rate * 3600.0) as i64;
    match resets_at {
        Some(r) if at >= r => {
            let hrs = (r - now).max(0) as f64 / 3600.0;
            Forecast::Safe {
                projected_pct_at_reset: Some((used + rate * hrs) / cap * 100.0),
            }
        }
        r => Forecast::ReachedAt {
            at,
            before_reset_s: r.map(|r| r - at),
        },
    }
}

/// Window forecast. Calibrates "amount per percent" from history inside the window
/// (`resets_at - kind.hours()` .. now), then applies the burn of the last `BURN_HOURS`.
/// Needs a known `used_pct`, a reset time and some history in the window.
pub fn forecast_window(w: &Window, history: &[HourBucket], now: i64) -> Forecast {
    forecast_after(w, history, 0.0, now)
}

/// [`forecast_window`] as if `extra` more units per hour (same unit as `history`: tokens)
/// were burned from now on, for example one more session. `extra <= 0` changes nothing.
pub fn forecast_after(w: &Window, history: &[HourBucket], extra: f64, now: i64) -> Forecast {
    let (Some(pct), Some(reset)) = (w.used_pct, w.resets_at) else {
        return Forecast::NoData;
    };
    if pct >= 100.0 {
        return Forecast::Reached;
    }
    let start_h = (reset - w.kind.hours() * 3600).div_euclid(3600);
    let now_h = now.div_euclid(3600);
    let in_window = sum_range(history, start_h, now_h + 1);
    if pct <= 0.0 || in_window <= 0.0 {
        return Forecast::NoData;
    }
    let per_pct = in_window / pct;
    let burn = sum_range(history, now_h + 1 - BURN_HOURS, now_h + 1) / BURN_HOURS as f64;
    let rate = (burn + extra.max(0.0)) / per_pct;
    project(now, 100.0 - pct, rate, Some(reset), pct, 100.0)
}

/// Hours with some use that a forecast needs before it may hold work back.
pub const RELIABLE_HOURS: usize = 3;

/// Whether the history inside `w` is thick enough to act on (a forecast may still be
/// shown when it is not; it just never holds the queue).
pub fn reliable(w: &Window, history: &[HourBucket], now: i64) -> bool {
    let Some(reset) = w.resets_at else {
        return false;
    };
    let from = (reset - w.kind.hours() * 3600).div_euclid(3600);
    let to = now.div_euclid(3600) + 1;
    history
        .iter()
        .filter(|b| b.hour >= from && b.hour < to && b.amount > 0.0)
        .count()
        >= RELIABLE_HOURS
}

/// The `n` sessions that used most: input is `(session id, tokens)` rows of one hour (a
/// session may appear more than once); output is summed per session, biggest first, ties
/// by id; sessions with no use are left out.
pub fn top_burners(usage_hour: &[(String, u64)], n: usize) -> Vec<(String, u64)> {
    let mut sum: std::collections::BTreeMap<&str, u64> = Default::default();
    for (id, t) in usage_hour {
        *sum.entry(id).or_default() += t;
    }
    let mut v: Vec<(String, u64)> = sum
        .into_iter()
        .filter(|(_, t)| *t > 0)
        .map(|(i, t)| (i.to_string(), t))
        .collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v.truncate(n);
    v
}

/// Reset time (epoch s) while the window is spent (`Forecast::Reached`) and the reset is still
/// ahead; `None` means a start is fine. A spent window without a known reset never holds:
/// nothing says when to look again.
pub fn spent_until(w: &Window, history: &[HourBucket], now: i64) -> Option<i64> {
    match (forecast_window(w, history, now), w.resets_at) {
        (Forecast::Reached, Some(r)) if r > now => Some(r),
        _ => None,
    }
}

/// Spend forecast (enterprise): `used` and `limit` in minor units, `history` is spend per hour
/// in the same unit, `resets_at` is the billing period end if known.
pub fn forecast_spend(
    used: f64,
    limit: f64,
    history: &[HourBucket],
    now: i64,
    resets_at: Option<i64>,
) -> Forecast {
    if limit <= 0.0 || history.is_empty() {
        return Forecast::NoData;
    }
    let now_h = now.div_euclid(3600);
    let rate = sum_range(history, now_h + 1 - BURN_HOURS, now_h + 1) / BURN_HOURS as f64;
    project(now, limit - used, rate, resets_at, used, limit)
}

/// Convenience: forecast for the spend block of a `Usage`.
pub fn forecast_usage_spend(
    u: &Usage,
    history: &[HourBucket],
    now: i64,
    resets_at: Option<i64>,
) -> Forecast {
    match u.spend.as_ref().and_then(|s| Some((s.used?, s.limit?))) {
        Some((used, limit)) => forecast_spend(
            used.amount_minor as f64,
            limit.amount_minor as f64,
            history,
            now,
            resets_at,
        ),
        None => Forecast::NoData,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ENT: &str = include_str!("ledger/fixtures/get_usage_enterprise.json");
    const PRO: &str = include_str!("ledger/fixtures/get_usage_pro.json");
    const EVT: &str = include_str!("ledger/fixtures/rate_limit_event.json");

    #[test]
    fn spent_until_only_inside_the_window() {
        let w = |pct, r| Window {
            kind: WindowKind::FiveHour,
            used_pct: pct,
            resets_at: r,
        };
        assert_eq!(spent_until(&w(Some(100.0), Some(500)), &[], 100), Some(500));
        assert_eq!(spent_until(&w(Some(100.0), Some(500)), &[], 500), None);
        assert_eq!(spent_until(&w(Some(100.0), None), &[], 100), None);
        assert_eq!(spent_until(&w(Some(40.0), Some(500)), &[], 100), None);
        assert_eq!(spent_until(&w(None, Some(500)), &[], 100), None);
    }

    #[test]
    fn enterprise() {
        let u = parse_usage(ENT);
        assert!(u.available && u.windows.is_empty() && !u.is_empty());
        assert_eq!(u.subscription_type.as_deref(), Some("enterprise"));
        let s = u.spend.unwrap();
        assert_eq!(s.percent, Some(42.5));
        assert_eq!(s.used.unwrap().major(), 42.5);
        assert_eq!(s.currency.as_deref(), Some("USD"));
        assert_eq!(u.extra_usage.unwrap().monthly_limit, Some(10000.0));
        assert_eq!(u.session.unwrap().total_cost_usd, Some(1.25));
    }

    #[test]
    fn pro_windows() {
        let u = parse_usage(PRO);
        assert_eq!(u.windows.len(), 3);
        let f = u.window(WindowKind::FiveHour).unwrap();
        assert_eq!(f.used_pct, Some(62.0));
        assert_eq!(f.resets_at, Some(1893474000));
        assert_eq!(
            u.window(WindowKind::SevenDayOpus).unwrap().used_pct,
            Some(12.5)
        );
        assert!(u.window(WindowKind::SevenDaySonnet).is_none());
    }

    #[test]
    fn lenient() {
        for s in [
            "",
            "[]",
            "null",
            "{}",
            r#"{"rate_limits":5}"#,
            r#"{"response":{"rate_limits":{"spend":{"percent":"x"}}}}"#,
        ] {
            let u = parse_usage(s);
            assert!(u.windows.is_empty());
        }
        assert!(!parse_usage("{}").available);
    }

    #[test]
    fn event() {
        let e = parse_rate_limit_event(EVT).unwrap();
        assert_eq!(e.status, LimitStatus::AllowedWarning);
        assert_eq!(e.window, Some(WindowKind::SevenDay));
        assert_eq!(e.resets_at, Some(1893657600));
        assert_eq!(e.overage_resets_at, Some(1896000000));
        assert!(!e.using_overage);
        assert!(parse_rate_limit_event(r#"{"type":"assistant"}"#).is_none());
        let o = parse_rate_limit_event(r#"{"type":"rate_limit_event","rate_limit_info":{"status":"zzz","rateLimitType":"overage","overageInUse":true}}"#).unwrap();
        assert_eq!(
            (o.status, o.window, o.using_overage),
            (LimitStatus::Unknown, None, true)
        );
    }

    fn hist(now_h: i64, v: &[f64]) -> Vec<HourBucket> {
        v.iter()
            .rev()
            .enumerate()
            .map(|(i, a)| HourBucket {
                hour: now_h - i as i64,
                amount: *a,
            })
            .collect()
    }

    #[test]
    fn window_forecast() {
        let now = 1_000_000 * 3600 + 600;
        let now_h = now / 3600;
        // 5h window, 4h elapsed: 600 tokens = 90% -> 6.67/pct; last hour 300 -> 45 pct/h.
        let h = hist(now_h, &[100.0, 100.0, 100.0, 300.0]);
        let w = Window {
            kind: WindowKind::FiveHour,
            used_pct: Some(90.0),
            resets_at: Some(now + 3600),
        };
        match forecast_window(&w, &h, now) {
            Forecast::ReachedAt { at, before_reset_s } => {
                assert_eq!(at, now + 800);
                assert_eq!(before_reset_s, Some(2800));
            }
            f => panic!("{f:?}"),
        }
        // Slow burn: safe, projected 50 + 12.5 at reset.
        let h2 = hist(now_h, &[100.0, 100.0, 100.0, 100.0]);
        let w2 = Window {
            used_pct: Some(50.0),
            ..w.clone()
        };
        match forecast_window(&w2, &h2, now) {
            Forecast::Safe {
                projected_pct_at_reset: Some(p),
            } => assert!((p - 62.5).abs() < 0.1),
            f => panic!("{f:?}"),
        }
        let h = h2;
        assert_eq!(
            forecast_window(
                &Window {
                    used_pct: None,
                    ..w.clone()
                },
                &h,
                now
            ),
            Forecast::NoData
        );
        assert_eq!(forecast_window(&w, &[], now), Forecast::NoData);
        assert_eq!(
            forecast_window(
                &Window {
                    used_pct: Some(100.0),
                    ..w
                },
                &h,
                now
            ),
            Forecast::Reached
        );
    }

    #[test]
    fn forecast_after_adds_a_session() {
        let now = 1_000_000 * 3600 + 600;
        let h = hist(now / 3600, &[100.0, 100.0, 100.0, 100.0]);
        let w = Window {
            kind: WindowKind::FiveHour,
            used_pct: Some(50.0),
            resets_at: Some(now + 3600),
        };
        // 100/h is 12.5 pct/h: safe. Another 300/h makes it 50 pct/h: reached in an hour.
        assert_eq!(
            forecast_after(&w, &h, 0.0, now),
            forecast_window(&w, &h, now)
        );
        assert!(matches!(
            forecast_window(&w, &h, now),
            Forecast::Safe { .. }
        ));
        assert!(matches!(
            forecast_after(&w, &h, 800.0, now),
            Forecast::ReachedAt { .. }
        ));
        assert_eq!(forecast_after(&w, &[], 500.0, now), Forecast::NoData);
        assert_eq!(
            forecast_after(&w, &h, -5.0, now),
            forecast_after(&w, &h, 0.0, now)
        );
    }

    #[test]
    fn thin_history_is_not_reliable() {
        let now = 1_000_000 * 3600 + 600;
        let w = Window {
            kind: WindowKind::FiveHour,
            used_pct: Some(50.0),
            resets_at: Some(now + 3600),
        };
        assert!(!reliable(&w, &hist(now / 3600, &[100.0, 100.0]), now));
        assert!(reliable(&w, &hist(now / 3600, &[100.0, 100.0, 5.0]), now));
        assert!(!reliable(&w, &hist(now / 3600, &[0.0, 0.0, 0.0, 9.0]), now));
        let no_reset = Window {
            resets_at: None,
            ..w
        };
        assert!(!reliable(&no_reset, &hist(now / 3600, &[1.0; 5]), now));
    }

    #[test]
    fn burners_sum_sort_and_cut() {
        let rows: Vec<(String, u64)> = [("b", 5), ("a", 5), ("c", 9), ("a", 1), ("z", 0), ("d", 2)]
            .iter()
            .map(|(i, t)| (i.to_string(), *t))
            .collect();
        let top = top_burners(&rows, 3);
        assert_eq!(top, vec![("c".into(), 9), ("a".into(), 6), ("b".into(), 5)]);
        assert_eq!(top_burners(&rows, 99).len(), 4, "zero use is left out");
        assert!(top_burners(&[], 5).is_empty());
    }

    #[test]
    fn spend_forecast() {
        let now = 2_000_000 * 3600;
        let h = hist(now / 3600, &[100.0, 250.0]);
        // 5750 left at 250/h = 23 h.
        match forecast_spend(4250.0, 10000.0, &h, now, None) {
            Forecast::ReachedAt {
                at,
                before_reset_s: None,
            } => assert_eq!(at, now + 23 * 3600),
            f => panic!("{f:?}"),
        }
        assert_eq!(
            forecast_spend(4250.0, 10000.0, &[], now, None),
            Forecast::NoData
        );
        assert_eq!(
            forecast_spend(10000.0, 10000.0, &h, now, None),
            Forecast::Reached
        );
        let idle = hist(now / 3600 - 5, &[10.0]);
        assert_eq!(
            forecast_spend(1.0, 100.0, &idle, now, None),
            Forecast::Safe {
                projected_pct_at_reset: None
            }
        );
        let u = parse_usage(ENT);
        assert!(matches!(
            forecast_usage_spend(&u, &h, now, None),
            Forecast::ReachedAt { .. }
        ));
    }

    #[test]
    fn parsing_is_cheap() {
        let t = std::time::Instant::now();
        for _ in 0..1000 {
            std::hint::black_box(parse_usage(ENT));
            std::hint::black_box(parse_rate_limit_event(EVT));
        }
        // Generous bound (debug build): well under 100 us each on average.
        assert!(t.elapsed().as_millis() < 500, "{:?}", t.elapsed());
    }
}
