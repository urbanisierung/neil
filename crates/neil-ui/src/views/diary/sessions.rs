//! Extra inspector rows of the Sessions view (plan 3 §3.2): what the session cost, its topic,
//! and when a cloud session last pushed. Drawn from the data the Ledger and Diary views
//! already loaded; nothing is read here.
use crate::model::UiState;
use crate::views::ledger::{
    self,
    model::{By, fmt_tokens, fmt_usd, show_usd},
};
use neil_core::Event;
use neil_core::diary;

/// `1.2M in / 48k out · ~$3.10 est.`, `cost unknown (cloud)`, or `None` when the ledger has
/// nothing on this session.
pub fn cost_line(ui: &UiState, id: &str) -> Option<String> {
    let d = &ui.hub.data.ledger;
    let meta = d.sessions.iter().find(|s| s.id.as_str() == id)?;
    if meta.location == "cloud" {
        return Some("cost unknown (cloud)".into());
    }
    if meta.unmeasured() {
        return Some("cost unknown (not measured)".into());
    }
    let rep = ledger::model::report(d, &("0000-00-00".into(), "9999-99-99".into()), By::Session);
    let l = rep
        .lines
        .iter()
        .find(|l| l.session.as_ref().is_some_and(|s| s.as_str() == id))?;
    let t = &l.tokens;
    let mut s = format!(
        "{}{} in / {} out",
        if l.partial { "≥ " } else { "" },
        fmt_tokens(t.input),
        fmt_tokens(t.output)
    );
    if ledger::usd_on(ui) {
        let u = show_usd(l.usd);
        if !u.is_empty() {
            s.push_str(&format!(" · {u} est."));
        }
        if let Some(a) = l.actual {
            s.push_str(&format!(" · {} ✓", fmt_usd(a)));
        }
    }
    Some(s)
}

/// `payments / retries`, with `?` while it is only proposed.
pub fn topic_line(ui: &UiState, id: &str) -> Option<String> {
    let d = &ui.hub.data.diary;
    let e = d.entries.iter().find(|e| e.id == id)?;
    let p = diary::topic_path(&d.topics, e.topic?)?;
    Some(match e.topic_origin.as_deref() {
        Some("proposed") => format!("{p} ?"),
        _ => p,
    })
}

/// `12m ago` of the newest `session.cloud_activity` event: its `last_commit_at` (the push),
/// else the time of the event itself.
pub fn last_push(events: &[Event], now: i64) -> Option<String> {
    let e = events
        .iter()
        .rev()
        .find(|e| e.kind == "session.cloud_activity")?;
    let at = e.data["last_commit_at"]
        .as_i64()
        .filter(|t| *t > 0)
        .unwrap_or_else(|| e.ts.unix_timestamp());
    let secs = (now - at).max(0) as u64;
    Some(format!("{} ago", crate::model::fmt_age(secs)))
}

/// Rows to insert after "Age": cost, topic, last push.
pub fn rows(
    ui: &UiState,
    id: &str,
    cloud: bool,
    events: &[Event],
    now: i64,
) -> Vec<(String, String)> {
    let mut v = vec![];
    if let Some(c) = cost_line(ui, id) {
        v.push(("Tokens".to_string(), c));
    }
    if let Some(t) = topic_line(ui, id) {
        v.push(("Topic".into(), t));
    }
    if cloud && let Some(p) = last_push(events, now) {
        v.push(("Last push".into(), p));
    }
    v
}

/// Put [`rows`] after the "Age" row of the inspector card.
pub fn insert(details: &mut Vec<(String, String)>, extra: Vec<(String, String)>) {
    let at = details
        .iter()
        .position(|(k, _)| k == "Age")
        .map_or(details.len(), |i| i + 1);
    for (n, r) in extra.into_iter().enumerate() {
        details.insert(at + n, r);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_core::SessionId;

    fn ev(ts: i64, data: serde_json::Value) -> Event {
        Event {
            id: 1,
            session_id: SessionId::new(),
            ts: time::OffsetDateTime::from_unix_timestamp(ts).unwrap(),
            kind: "session.cloud_activity".into(),
            data,
        }
    }

    #[test]
    fn last_push_is_the_commit_time_not_the_event_time() {
        let now = 100_000;
        let e = ev(
            now - 43,
            serde_json::json!({"last_commit_at": now - 13 * 3600}),
        );
        assert_eq!(last_push(&[e], now), Some("13h ago".into()));
        for d in [
            serde_json::json!({}),
            serde_json::json!({"last_commit_at": 0}),
        ] {
            let e = ev(now - 120, d);
            assert_eq!(last_push(&[e], now), Some("2m ago".into()));
        }
    }
}
