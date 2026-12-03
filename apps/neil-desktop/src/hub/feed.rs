//! Feed view: the events subscriptions recorded (plan 3 §3.4). Read from the subscription
//! host session's `session_events`, which were redacted when they were written; nothing here
//! adds a path around that. The read watermark (`feed.read_upto`) is read from `ui_kv`; the
//! window writes it back through `Cmd::HubKv`.
use super::HubCtx;
use neil_core::Event as Stored;
use neil_ui::registry::ViewId;
use neil_ui::views::feed::{Data, Event, READ_KEY, SubInfo};
use serde_json::Value;
use std::sync::{Arc, Weak};
use std::time::Duration;

/// Kinds the Feed shows: `gh.*` (one per GitHub event name), `claude.message` and the
/// subscription status events.
fn kinds() -> Vec<String> {
    let mut v: Vec<String> = neil_core::config::subscription::GITHUB_EVENTS
        .iter()
        .map(|n| format!("gh.{n}"))
        .collect();
    v.extend(
        [
            "claude.message",
            "sub.failed",
            "sub.recovered",
            "sub.budget_exhausted",
        ]
        .map(String::from),
    );
    v
}

fn recent(ctx: &HubCtx, limit: usize) -> Vec<Stored> {
    let k = kinds();
    let k: Vec<&str> = k.iter().map(String::as_str).collect();
    ctx.db.recent_events(&k, limit).unwrap_or_default()
}

/// How many events the list holds.
const LIMIT: usize = 500;
/// How often the background task looks for something new.
const POLL: Duration = Duration::from_secs(15);

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

fn utc_offset() -> i64 {
    time::UtcOffset::current_local_offset()
        .map(|o| i64::from(o.whole_seconds()))
        .unwrap_or(0)
}

/// A cheap fingerprint of what the view shows: when it changes, the view is reloaded.
fn signature(ctx: &HubCtx) -> String {
    let max = recent(ctx, 1).first().map_or(0, |e| e.id);
    let subs = ctx
        .db
        .subs()
        .unwrap_or_default()
        .iter()
        .map(|s| {
            format!(
                "{}|{}|{:?}|{}|{}",
                s.id, s.paused, s.last_run, s.runs_today, s.last_error
            )
        })
        .collect::<Vec<_>>()
        .join(";");
    format!("{max};{subs}")
}

/// Looks for new events every [`POLL`] and tells the window; ends with the hub.
pub fn spawn(ctx: &Arc<HubCtx>) {
    let ctx: Weak<HubCtx> = Arc::downgrade(ctx);
    let task = move || {
        let mut last = ctx.upgrade().map(|c| signature(&c));
        loop {
            std::thread::sleep(POLL);
            let Some(c) = ctx.upgrade() else { return };
            let sig = signature(&c);
            if last.as_ref() != Some(&sig) {
                last = Some(sig);
                let _ = c.changed.send(ViewId::Feed);
            }
        }
    };
    if let Err(e) = std::thread::Builder::new()
        .name("hub-feed".into())
        .spawn(task)
    {
        tracing::warn!(error = %e, "feed watcher not started");
    }
}

fn text<'a>(d: &'a Value, k: &str) -> &'a str {
    d.get(k).and_then(Value::as_str).unwrap_or_default()
}

/// The one-line title and the plain body of a stored event.
fn compose(e: &Stored) -> (String, String) {
    let d = &e.data;
    let number = d.get("number").and_then(Value::as_u64);
    let n = number.map(|n| format!(" #{n}")).unwrap_or_default();
    match e.kind.as_str() {
        "claude.message" => (
            format!("{} in {}", text(d, "author"), text(d, "target")),
            text(d, "text").to_string(),
        ),
        "sub.failed" => ("failed".into(), text(d, "error").to_string()),
        "sub.recovered" => ("recovered".into(), String::new()),
        "sub.budget_exhausted" => ("daily run limit reached".into(), String::new()),
        k => {
            let what = k.trim_start_matches("gh.").replace('_', " ");
            let label = match text(d, "label") {
                "" => String::new(),
                l => format!(" `{l}`"),
            };
            let who = match text(d, "actor") {
                "" => String::new(),
                a => format!("@{a}"),
            };
            let body = [
                who,
                text(d, "title").to_string(),
                text(d, "body").to_string(),
            ]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
            (format!("{what}{n}{label}"), body)
        }
    }
}

fn event(e: &Stored) -> Event {
    let (title, detail) = compose(e);
    Event {
        id: e.id,
        ts: e.ts.unix_timestamp(),
        kind: e.kind.clone(),
        sub: text(&e.data, "sub").to_string(),
        title,
        detail,
        repo: Some(text(&e.data, "repo"))
            .filter(|r| !r.is_empty())
            .map(str::to_string),
        number: e.data.get("number").and_then(Value::as_u64),
    }
}

/// The view's data now. Called on a blocking thread.
pub fn load(ctx: &HubCtx) -> Data {
    let at = now();
    let host = ctx.db.sub_host(at).ok();
    let events = recent(ctx, LIMIT)
        .iter()
        .filter(|e| host.as_ref().is_none_or(|h| e.session_id == *h))
        .map(event)
        .collect();
    let today = neil_subscribe::connector::utc_day(at);
    let spend = ctx
        .db
        .usage_agg(neil_storage::UsageGroup::Owner, &today, &today)
        .unwrap_or_default();
    let subs = ctx
        .db
        .subs()
        .unwrap_or_default()
        .into_iter()
        .map(|s| {
            let cfg = ctx.cfg.subscription.iter().find(|c| c.id == s.id);
            let cents: f64 = spend
                .iter()
                .filter(|a| a.key == s.id)
                .filter_map(|a| a.usd_actual)
                .sum();
            SubInfo {
                kind: cfg.map(|c| c.kind.clone()).unwrap_or_default(),
                runs_max: cfg.filter(|c| c.kind == "claude").map(|c| c.runs_per_day()),
                runs_today: if s.day == today { s.runs_today } else { 0 },
                spend_cents: (cents > 0.0).then(|| (cents * 100.0).round() as u64),
                paused: s.paused,
                last_run: s.last_run,
                last_error: s.last_error,
                id: s.id,
            }
        })
        .collect();
    let read_upto = ctx
        .db
        .ui_kv_get(READ_KEY)
        .ok()
        .flatten()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0);
    Data {
        events,
        subs,
        read_upto,
        now: at,
        utc_offset: utc_offset(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_core::SessionId;
    use serde_json::json;

    fn stored(kind: &str, data: Value) -> Stored {
        Stored {
            id: 7,
            session_id: SessionId::new(),
            ts: time::OffsetDateTime::from_unix_timestamp(1_700_000_000).unwrap(),
            kind: kind.into(),
            data,
        }
    }

    #[test]
    fn a_github_event_keeps_its_source_and_shows_text_as_data() {
        let e = event(&stored(
            "gh.review",
            json!({"sub": "api-prs", "repo": "acme/api", "number": 482, "actor": "sam",
                   "title": "Cap backoff", "body": "see https://x.example <b>hi</b>",
                   "url": "https://evil.example/not-used"}),
        ));
        assert_eq!(e.title, "review #482");
        assert_eq!((e.repo.as_deref(), e.number), (Some("acme/api"), Some(482)));
        assert!(e.detail.contains("https://x.example <b>hi</b>"));
        assert_eq!(e.sub, "api-prs");
    }

    #[test]
    fn status_and_claude_events_have_no_source() {
        let f = event(&stored("sub.failed", json!({"sub": "s", "error": "boom"})));
        assert_eq!((f.title.as_str(), f.detail.as_str()), ("failed", "boom"));
        assert!(f.repo.is_none() && f.number.is_none());
        let m = event(&stored(
            "claude.message",
            json!({"sub": "s", "author": "ann", "target": "#ops", "text": "hi"}),
        ));
        assert_eq!(m.title, "ann in #ops");
    }

    #[test]
    fn kinds_cover_every_github_event_name() {
        let k = kinds();
        assert!(k.contains(&"gh.pr_merged".to_string()) && k.contains(&"sub.failed".to_string()));
    }
}
