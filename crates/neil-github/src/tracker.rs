use crate::gh::PrSnapshot;
use serde_json::{Value, json};

/// Diff two snapshots into tracker events (`pr.*`).
pub fn to_tracker_event(prev: Option<&PrSnapshot>, cur: &PrSnapshot) -> Vec<(String, Value)> {
    let base = json!({"number": cur.number, "url": cur.url});
    let ev = |k: &str, extra: Value| {
        let mut d = base.clone();
        if let (Some(m), Value::Object(e)) = (d.as_object_mut(), extra) {
            m.extend(e);
        }
        (k.to_string(), d)
    };
    let mut out = Vec::new();
    let Some(p) = prev else {
        out.push(ev(
            "pr.seen",
            json!({"state": cur.state, "checks": cur.checks}),
        ));
        if cur.checks == "failure" {
            out.push(ev("pr.checks_failed", json!({})));
        }
        return out;
    };
    if p.state != cur.state {
        let k = match cur.state.as_str() {
            "MERGED" => "pr.merged",
            "CLOSED" => "pr.closed",
            _ => "pr.reopened",
        };
        out.push(ev(k, json!({"from": p.state})));
    }
    if p.is_draft && !cur.is_draft {
        out.push(ev("pr.ready", json!({})));
    }
    if p.head_sha != cur.head_sha {
        out.push(ev("pr.pushed", json!({"head_sha": cur.head_sha})));
    }
    if p.checks != cur.checks {
        let k = match cur.checks.as_str() {
            "failure" => "pr.checks_failed",
            "success" => "pr.checks_passed",
            "pending" => "pr.checks_pending",
            _ => "pr.checks_none",
        };
        out.push(ev(k, json!({"from": p.checks})));
    }
    if !p.review_requested && cur.review_requested {
        out.push(ev("pr.review_requested", json!({})));
    }
    if p.review_decision != cur.review_decision {
        match cur.review_decision.as_deref() {
            Some("APPROVED") => out.push(ev("pr.approved", json!({}))),
            Some("CHANGES_REQUESTED") => out.push(ev("pr.changes_requested", json!({}))),
            _ => {}
        }
    }
    if p.auto_merge != cur.auto_merge {
        let k = if cur.auto_merge {
            "pr.auto_merge_enabled"
        } else {
            "pr.auto_merge_disabled"
        };
        out.push(ev(k, json!({})));
    }
    if cur.comments > p.comments {
        out.push(ev(
            "pr.commented",
            json!({"new": cur.comments - p.comments}),
        ));
    }
    out
}
