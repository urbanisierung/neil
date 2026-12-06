//! Plan limits: what `neil usage` prints, what the Ledger header shows, the poller step that
//! turns a stored answer into notifications, and the gate the queue asks before it starts work.
//!
//! This file only READS what the cloud host stored (`limits_snapshot` `get_usage`, `limits`
//! rows from `rate_limit_event`, `usage_hour`). It never spawns Claude and never waits on the
//! network, so every function here is safe on a blocking thread and none runs on the UI thread.
//! Server numbers are shown as they are; forecasts are estimates and say so.
use neil_core::config::Config;
use neil_core::limits::{HourBucket, LimitStatus, LiveStatus, Usage, WindowKind, parse_usage};
use neil_storage::{Db, LimitRow};
use neil_ui::views::ledger::limits::{self, Input, Level, LimitsView};
use serde_json::json;

/// Source name the cloud host stores `get_usage` answers under.
pub const SRC_USAGE: &str = "get_usage";
pub const SRC_EVENT: &str = "rate_limit_event";
/// Hours of local-transcript history behind a forecast (a 7-day window plus a margin).
const HISTORY_HOURS: i64 = 7 * 24 + 2;

/// One profile's inputs, owned.
pub struct Owned {
    pub profile: String,
    pub usage: Usage,
    pub seen_at: i64,
    pub live: Option<LiveStatus>,
    pub tokens: Vec<HourBucket>,
    pub spend: Vec<HourBucket>,
}

fn live_of(r: &LimitRow) -> LiveStatus {
    let status = match r.status.as_str() {
        "allowed" => LimitStatus::Allowed,
        "allowed_warning" => LimitStatus::AllowedWarning,
        "rejected" => LimitStatus::Rejected,
        _ => LimitStatus::Unknown,
    };
    LiveStatus {
        status,
        status_raw: r.status.clone(),
        limit_type: Some(r.window.clone()),
        window: WindowKind::from_key(&r.window),
        resets_at: r.resets_at,
        using_overage: false,
        overage_status: None,
        overage_resets_at: None,
    }
}

/// Profiles to show: configured ones plus any that have stored limits.
fn profiles(db: &Db, cfg: &Config) -> Vec<String> {
    let mut v: Vec<String> = cfg.profiles.keys().cloned().collect();
    for r in db.limits(None).unwrap_or_default() {
        if !v.contains(&r.profile) {
            v.push(r.profile);
        }
    }
    if v.is_empty() {
        v.push("default".into());
    }
    v
}

/// Read everything stored for every profile. Pure DB reads.
pub fn gather(db: &Db, cfg: &Config, now: i64) -> Vec<Owned> {
    let mut out = vec![];
    for p in profiles(db, cfg) {
        let rows = db.limits(Some(&p)).unwrap_or_default();
        let snap = db.limit_snapshot(&p, SRC_USAGE).ok().flatten();
        let mut usage = snap
            .as_ref()
            .map(|s| parse_usage(&s.raw))
            .unwrap_or_default();
        let mut seen_at = snap.as_ref().map_or(0, |s| s.seen_at);
        // Windows from other sources (status line) fill in when `get_usage` gave none.
        if usage.windows.is_empty() {
            for r in rows
                .iter()
                .filter(|r| r.source != SRC_EVENT && r.source != SRC_USAGE)
            {
                if let Some(k) = WindowKind::from_key(&r.window) {
                    usage.windows.push(neil_core::limits::Window {
                        kind: k,
                        used_pct: r.used_pct,
                        resets_at: r.resets_at,
                    });
                    seen_at = seen_at.max(r.seen_at);
                }
            }
        }
        let live = rows
            .iter()
            .filter(|r| r.source == SRC_EVENT)
            .max_by_key(|r| r.seen_at)
            .map(|r| {
                seen_at = seen_at.max(r.seen_at);
                live_of(r)
            });
        let from = (now / 3600 - HISTORY_HOURS) * 3600;
        let mut tokens: std::collections::BTreeMap<i64, f64> = Default::default();
        let mut spend: std::collections::BTreeMap<i64, f64> = Default::default();
        for h in db
            .usage_hours(Some(&p), from, now + 3600)
            .unwrap_or_default()
        {
            // per-hour spend rows (cloud_api_source::SPEND_MODEL_PREFIX) are money (`input` in
            // minor units), not tokens
            if h.model.starts_with("spend:") {
                *spend.entry(h.hour / 3600).or_default() += h.input as f64;
            } else {
                *tokens.entry(h.hour / 3600).or_default() += (h.input + h.output) as f64;
            }
        }
        let buckets = |m: std::collections::BTreeMap<i64, f64>| -> Vec<HourBucket> {
            m.into_iter()
                .map(|(hour, amount)| HourBucket { hour, amount })
                .collect()
        };
        out.push(Owned {
            profile: p,
            usage,
            seen_at,
            live,
            tokens: buckets(tokens),
            spend: buckets(spend),
        });
    }
    out
}

pub fn view_of(owned: &[Owned], now: i64, offset: i32) -> LimitsView {
    let inputs: Vec<Input> = owned
        .iter()
        .map(|o| Input {
            profile: &o.profile,
            usage: &o.usage,
            seen_at: o.seen_at,
            live: o.live.as_ref(),
            tokens: &o.tokens,
            spend: &o.spend,
        })
        .collect();
    limits::build(&inputs, now, offset)
}

/// The Ledger header's data.
pub fn view(db: &Db, cfg: &Config, now: i64, offset: i32) -> LimitsView {
    view_of(&gather(db, cfg, now), now, offset)
}

// ---- `neil usage` ----

fn line_json(l: &limits::LimitLine) -> serde_json::Value {
    json!({
        "profile": l.profile, "window": l.label, "used_pct": l.pct,
        "level": format!("{:?}", l.level).to_lowercase(),
        "resets_at": l.resets_at, "info": l.info,
        // Estimates are marked as such; null when there is too little data.
        "forecast_estimate": (!l.forecast.is_empty()).then_some(&l.forecast),
    })
}

pub fn render(v: &LimitsView, as_json: bool) -> String {
    if as_json {
        let o = json!({
            "known": !v.is_unknown(), "as_of": v.as_of, "stale": v.stale,
            "lines": v.lines.iter().map(line_json).collect::<Vec<_>>(),
        });
        return format!("{}\n", serde_json::to_string_pretty(&o).unwrap_or_default());
    }
    v.text().join("\n") + "\n"
}

pub fn run(w: &crate::wire::Wire, as_json: bool) -> anyhow::Result<std::process::ExitCode> {
    let v = view(
        &w.db,
        &w.cfg,
        crate::ledger_cmd::now_unix(),
        crate::ledger_cmd::local_offset(),
    );
    print!("{}", render(&v, as_json));
    Ok(std::process::ExitCode::SUCCESS)
}

// ---- notifications ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub enum Event {
    Warn,
    Hit,
    Reset,
}

/// State machine behind the notifications. `prev` is the stored state (`""`, `ok`, `warn`,
/// `hit`); returns the new state and the event to announce, if any. Stale data never fires.
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub fn transition(
    prev: &str,
    level: Level,
    pct: Option<f64>,
    resets_at: Option<i64>,
    now: i64,
) -> (&'static str, Option<Event>) {
    if level == Level::Grey {
        // Unknown or old: keep the state, say nothing. A passed reset still ends a hit.
        return match (prev, resets_at) {
            ("hit", Some(r)) if r <= now => ("ok", Some(Event::Reset)),
            ("hit", _) => ("hit", None),
            ("warn", _) => ("warn", None),
            _ => ("ok", None),
        };
    }
    let hit = level == Level::Hot && (pct.is_none_or(|p| p >= 100.0));
    match (prev, hit, level) {
        (_, true, _) if prev != "hit" => ("hit", Some(Event::Hit)),
        (_, true, _) => ("hit", None),
        ("hit", false, _) => ("ok", Some(Event::Reset)),
        ("warn", false, Level::Warn | Level::Hot) => ("warn", None),
        (_, false, Level::Warn | Level::Hot) => ("warn", Some(Event::Warn)),
        _ => ("ok", None),
    }
}

#[cfg_attr(not(feature = "gui"), allow(dead_code))]
fn message(l: &limits::LimitLine, e: Event, offset: i32) -> (String, String) {
    let who = format!("{} {}", l.profile, l.label);
    match e {
        Event::Warn => (
            format!("{who} limit at {:.0}%", l.pct.unwrap_or(0.0)),
            format!("{}. {}", l.reset, l.forecast)
                .trim()
                .trim_end_matches('.')
                .to_string(),
        ),
        Event::Hit => (
            format!("{who} limit reached"),
            match l.resets_at {
                Some(r) => format!("Work resumes after {}.", limits::clock(r, offset)),
                None => "Neil does not know when it resets.".into(),
            },
        ),
        Event::Reset => (
            format!("{who} limit is open again"),
            "You can start work again.".into(),
        ),
    }
}

/// One poller step: compare each line with the stored state and send what changed. `send`
/// returns whether the user was shown it; the state only moves then (so a missed
/// notification is tried again). Returns the number sent.
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub fn notify_pass(
    db: &Db,
    v: &LimitsView,
    now: i64,
    offset: i32,
    send: &dyn Fn(Event, &str, &str) -> bool,
) -> usize {
    let mut sent = 0;
    for l in &v.lines {
        let key = format!("limits.state.{}.{}", l.profile, l.label);
        let prev = db.ui_kv_get(&key).ok().flatten().unwrap_or_default();
        let (next, ev) = transition(&prev, l.level, l.pct, l.resets_at, now);
        match ev {
            Some(e) => {
                let (t, b) = message(l, e, offset);
                if send(e, &t, &b) {
                    let _ = db.ui_kv_set(&key, next);
                    sent += 1;
                }
            }
            None if next != prev => {
                let _ = db.ui_kv_set(&key, next);
            }
            None => {}
        }
    }
    sent
}

// ---- queue hook ----

/// Answer to "may a queued session start on this profile now?".
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Gate {
    Go,
    /// A limit is reached; `until` is the reset (epoch s) when known.
    Wait {
        until: Option<i64>,
        why: String,
    },
}

/// Pure: block only on a *fresh*, *reached* limit (100 % or `rejected`). Warnings never block.
pub fn gate_of(v: &LimitsView, profile: &str, now: i64) -> Gate {
    let blocking = v
        .lines
        .iter()
        .filter(|l| l.profile == profile && l.level == Level::Hot)
        .filter(|l| l.pct.is_none_or(|p| p >= 100.0))
        .filter(|l| l.resets_at.is_none_or(|r| r > now));
    match blocking.max_by_key(|l| l.resets_at.unwrap_or(i64::MAX)) {
        Some(l) => Gate::Wait {
            until: l.resets_at,
            why: format!("{} limit reached", l.label),
        },
        None => Gate::Go,
    }
}

/// For the queue: read-only and cheap, call it from a blocking context.
pub fn queue_gate(db: &Db, cfg: &Config, profile: &str, now: i64) -> Gate {
    gate_of(&view(db, cfg, now, 0), profile, now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const NOW: i64 = 1_796_300_000;
    fn put(db: &Db, window: &str, pct: f64, status: &str, reset: i64, source: &str) {
        db.put_limit(&LimitRow {
            profile: "default".into(),
            window: window.into(),
            used_pct: Some(pct),
            status: status.into(),
            resets_at: Some(reset),
            source: source.into(),
            seen_at: NOW - 30,
            raw: "{}".into(),
        })
        .unwrap();
    }

    #[test]
    fn nothing_stored_is_unknown_not_zero() {
        let db = Db::open_in_memory().unwrap();
        let v = view(&db, &Config::default(), NOW, 0);
        assert!(v.is_unknown());
        assert_eq!(render(&v, false).lines().next(), Some("usage: unknown"));
        let j: serde_json::Value = serde_json::from_str(&render(&v, true)).unwrap();
        assert_eq!(j["known"], false);
    }

    #[test]
    fn snapshot_enterprise_and_json() {
        let db = Db::open_in_memory().unwrap();
        db.put_limit_snapshot(&neil_storage::LimitSnapshot {
            profile: "default".into(),
            source: SRC_USAGE.into(),
            seen_at: NOW - 10,
            raw: include_str!(
                "../../../crates/neil-core/src/ledger/fixtures/get_usage_enterprise.json"
            )
            .into(),
        })
        .unwrap();
        let v = view(&db, &Config::default(), NOW, 0);
        assert_eq!(v.lines[0].label, "spend");
        let j: serde_json::Value = serde_json::from_str(&render(&v, true)).unwrap();
        assert_eq!(j["lines"][0]["window"], "spend");
        assert!(j["lines"][0]["forecast_estimate"].is_null());
    }

    #[test]
    fn spend_rows_feed_the_spend_forecast_not_the_tokens() {
        let db = Db::open_in_memory().unwrap();
        db.put_limit_snapshot(&neil_storage::LimitSnapshot {
            profile: "default".into(),
            source: SRC_USAGE.into(),
            seen_at: NOW - 10,
            raw: include_str!(
                "../../../crates/neil-core/src/ledger/fixtures/get_usage_enterprise.json"
            )
            .into(),
        })
        .unwrap();
        let row = |hour: i64, model: &str, input: u64| neil_storage::UsageHourRow {
            profile: "default".into(),
            hour,
            model: model.into(),
            input,
            output: 0,
            cache_read: 0,
            cache_write_5m: 0,
            cache_write_1h: 0,
            messages: 1,
        };
        db.add_usage_hour(&row(NOW / 3600 * 3600, "spend:USD", 500))
            .unwrap();
        let o = gather(&db, &Config::default(), NOW);
        assert_eq!(o[0].spend.len(), 1);
        assert_eq!(o[0].spend[0].amount, 500.0);
        assert!(o[0].tokens.is_empty());
        let v = view_of(&o, NOW, 0);
        assert!(
            v.lines[0].forecast.is_empty() || v.lines[0].forecast.starts_with("estimate"),
            "{}",
            v.lines[0].forecast
        );
    }

    #[test]
    fn statusline_rows_and_live_rejection() {
        let db = Db::open_in_memory().unwrap();
        put(
            &db,
            "five_hour",
            80.0,
            "allowed_warning",
            NOW + 3600,
            "statusline",
        );
        put(&db, "five_hour", 100.0, "rejected", NOW + 3600, SRC_EVENT);
        let v = view(&db, &Config::default(), NOW, 0);
        assert_eq!(v.lines[0].level, Level::Hot);
        assert_eq!(
            gate_of(&v, "default", NOW),
            Gate::Wait {
                until: Some(NOW + 3600),
                why: "5h limit reached".into()
            }
        );
        assert_eq!(gate_of(&v, "other", NOW), Gate::Go);
        assert_eq!(gate_of(&v, "default", NOW + 7200), Gate::Go);
    }

    #[test]
    fn warning_does_not_block() {
        let db = Db::open_in_memory().unwrap();
        put(
            &db,
            "five_hour",
            92.0,
            "allowed_warning",
            NOW + 3600,
            "statusline",
        );
        let v = view(&db, &Config::default(), NOW, 0);
        assert_eq!(gate_of(&v, "default", NOW), Gate::Go);
    }

    #[test]
    fn transitions() {
        let q = Level::Quiet;
        assert_eq!(transition("", q, Some(10.0), None, 0), ("ok", None));
        assert_eq!(
            transition("ok", Level::Warn, Some(80.0), None, 0),
            ("warn", Some(Event::Warn))
        );
        assert_eq!(
            transition("warn", Level::Warn, Some(80.0), None, 0),
            ("warn", None)
        );
        assert_eq!(
            transition("warn", Level::Hot, Some(100.0), None, 0),
            ("hit", Some(Event::Hit))
        );
        assert_eq!(
            transition("hit", Level::Hot, Some(100.0), None, 0),
            ("hit", None)
        );
        assert_eq!(
            transition("hit", q, Some(2.0), None, 0),
            ("ok", Some(Event::Reset))
        );
        assert_eq!(
            transition("hit", Level::Grey, None, Some(5), 10),
            ("ok", Some(Event::Reset))
        );
        assert_eq!(
            transition("warn", Level::Grey, None, None, 10),
            ("warn", None)
        );
        // 90 % is red but not reached: a warning, not a hit.
        assert_eq!(
            transition("ok", Level::Hot, Some(95.0), None, 0),
            ("warn", Some(Event::Warn))
        );
    }

    #[test]
    fn notify_pass_sends_once_and_retries_when_not_shown() {
        let db = Db::open_in_memory().unwrap();
        put(
            &db,
            "five_hour",
            80.0,
            "allowed_warning",
            NOW + 3600,
            "statusline",
        );
        let v = view(&db, &Config::default(), NOW, 0);
        let seen = RefCell::new(vec![]);
        let no = |_: Event, t: &str, _: &str| {
            seen.borrow_mut().push(t.to_string());
            false
        };
        assert_eq!(notify_pass(&db, &v, NOW, 0, &no), 0);
        let yes = |_: Event, t: &str, _: &str| {
            seen.borrow_mut().push(t.to_string());
            true
        };
        assert_eq!(notify_pass(&db, &v, NOW, 0, &yes), 1);
        assert_eq!(notify_pass(&db, &v, NOW, 0, &yes), 0);
        assert_eq!(seen.borrow().len(), 2);
        assert!(seen.borrow()[0].contains("80%"), "{:?}", seen.borrow());
    }
}
