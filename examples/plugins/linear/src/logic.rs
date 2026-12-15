//! Pure logic of the Linear connector: request body, GraphQL answer -> events, cursor.
//! No host calls here, so it is tested natively with canned JSON.
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const ISSUE_ASSIGNED: &str = "linear.issue_assigned";
pub const ISSUE_STATE_CHANGED: &str = "linear.issue_state_changed";
/// Used when there is no cursor yet (first poll).
const EPOCH: &str = "1970-01-01T00:00:00.000Z";
const MAX_SEEN: usize = 400;
const MAX_TEXT: usize = 200;

const QUERY: &str = "query($since: DateTimeOrDuration!) { viewer { assignedIssues(first: 50, \
orderBy: updatedAt, filter: { updatedAt: { gt: $since } }) { nodes { id identifier title url \
updatedAt state { name } history(first: 1) { nodes { actor { name } } } } } } }";

/// An event to emit: a declared kind and its data.
#[derive(Debug, Clone, PartialEq)]
pub struct Emit {
    pub kind: &'static str,
    pub data: Value,
}

/// Last seen state per issue id: `id -> (state name, updatedAt)`.
pub type Seen = BTreeMap<String, (String, String)>;

#[derive(Debug, PartialEq)]
pub struct Outcome {
    pub events: Vec<Emit>,
    /// The next cursor (`None`: unchanged).
    pub cursor: Option<String>,
    pub seen: Seen,
}

/// The GraphQL POST body for the poll.
pub fn request_body(cursor: Option<&str>) -> String {
    json!({ "query": QUERY, "variables": { "since": cursor.unwrap_or(EPOCH) } }).to_string()
}

fn cut(s: &str) -> String {
    s.chars().take(MAX_TEXT).collect()
}

/// Turn the answer into events. Without a cursor this is the baseline: it records the
/// state of every issue and emits nothing. With one, an issue not seen before is
/// `issue_assigned` and a changed state is `issue_state_changed`.
pub fn process(body: &str, cursor: Option<&str>, mut seen: Seen) -> Result<Outcome, String> {
    let v: Value = serde_json::from_str(body).map_err(|e| format!("bad json: {e}"))?;
    if let Some(errs) = v.get("errors").and_then(Value::as_array)
        && !errs.is_empty()
    {
        let msg = errs[0]
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("unknown error");
        return Err(format!("linear: {}", cut(msg)));
    }
    let nodes = v
        .pointer("/data/viewer/assignedIssues/nodes")
        .and_then(Value::as_array)
        .ok_or("linear: no data.viewer.assignedIssues.nodes")?;
    // Oldest first, so events and the cursor advance in order.
    let mut issues: Vec<&Value> = nodes
        .iter()
        .filter(|n| n.get("id").and_then(Value::as_str).is_some())
        .collect();
    issues.sort_by_key(|n| n["updatedAt"].as_str().unwrap_or("").to_string());
    let mut events = Vec::new();
    let mut next = cursor.map(String::from);
    for n in issues {
        let id = n["id"].as_str().unwrap_or_default();
        let updated = n["updatedAt"].as_str().unwrap_or_default();
        let state = n
            .pointer("/state/name")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let mut data = json!({
            "identifier": n["identifier"].as_str().unwrap_or_default(),
            "title": cut(n["title"].as_str().unwrap_or_default()),
            "state": state,
            "url": n["url"].as_str().unwrap_or_default(),
        });
        if let Some(actor) = n
            .pointer("/history/nodes/0/actor/name")
            .and_then(Value::as_str)
        {
            data["actor"] = json!(cut(actor));
        }
        if cursor.is_some() {
            match seen.get(id) {
                None => events.push(Emit {
                    kind: ISSUE_ASSIGNED,
                    data,
                }),
                Some((old, _)) if old != state => events.push(Emit {
                    kind: ISSUE_STATE_CHANGED,
                    data,
                }),
                Some(_) => {}
            }
        }
        seen.insert(id.to_string(), (state.to_string(), updated.to_string()));
        if !updated.is_empty() && next.as_deref().is_none_or(|c| updated > c) {
            next = Some(updated.to_string());
        }
    }
    // Keep the kv value small: drop the least recently updated issues.
    while seen.len() > MAX_SEEN {
        let oldest = seen
            .iter()
            .min_by(|a, b| a.1.1.cmp(&b.1.1))
            .map(|(k, _)| k.clone());
        match oldest {
            Some(k) => seen.remove(&k),
            None => break,
        };
    }
    let cursor = if next.as_deref() == cursor {
        None
    } else {
        next
    };
    Ok(Outcome {
        events,
        cursor,
        seen,
    })
}

pub fn seen_to_json(seen: &Seen) -> String {
    serde_json::to_string(seen).unwrap_or_else(|_| "{}".into())
}

/// A damaged kv value is treated as empty (the next poll re-learns the states).
pub fn seen_from_json(s: &str) -> Seen {
    serde_json::from_str(s).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: &str = r#"{"data":{"viewer":{"assignedIssues":{"nodes":[
      {"id":"u2","identifier":"ENG-2","title":"Second","url":"https://linear.app/x/issue/ENG-2",
       "updatedAt":"2026-05-02T10:00:00.000Z","state":{"name":"Todo"},"history":{"nodes":[]}},
      {"id":"u1","identifier":"ENG-1","title":"First","url":"https://linear.app/x/issue/ENG-1",
       "updatedAt":"2026-05-01T10:00:00.000Z","state":{"name":"In Progress"},
       "history":{"nodes":[{"actor":{"name":"Ada"}}]}}]}}}}"#;

    const NEXT: &str = r#"{"data":{"viewer":{"assignedIssues":{"nodes":[
      {"id":"u1","identifier":"ENG-1","title":"First","url":"https://linear.app/x/issue/ENG-1",
       "updatedAt":"2026-05-03T09:00:00.000Z","state":{"name":"Done"},
       "history":{"nodes":[{"actor":{"name":"Ada"}}]}},
      {"id":"u2","identifier":"ENG-2","title":"Second","url":"https://linear.app/x/issue/ENG-2",
       "updatedAt":"2026-05-03T09:30:00.000Z","state":{"name":"Todo"},"history":{"nodes":[]}},
      {"id":"u3","identifier":"ENG-3","title":"Third","url":"https://linear.app/x/issue/ENG-3",
       "updatedAt":"2026-05-03T10:00:00.000Z","state":{"name":"Todo"},"history":{"nodes":[]}}]}}}}"#;

    #[test]
    fn baseline_emits_nothing_and_learns_states() {
        let o = process(FIRST, None, Seen::new()).unwrap();
        assert!(o.events.is_empty());
        assert_eq!(o.cursor.as_deref(), Some("2026-05-02T10:00:00.000Z"));
        assert_eq!(o.seen["u1"].0, "In Progress");
        assert_eq!(o.seen.len(), 2);
    }

    #[test]
    fn new_issue_and_state_change_are_emitted_in_order() {
        let base = process(FIRST, None, Seen::new()).unwrap();
        let o = process(NEXT, base.cursor.as_deref(), base.seen).unwrap();
        let kinds: Vec<_> = o.events.iter().map(|e| e.kind).collect();
        // u2 is unchanged (state Todo), u1 changed, u3 is new; oldest first.
        assert_eq!(kinds, [ISSUE_STATE_CHANGED, ISSUE_ASSIGNED]);
        assert_eq!(o.events[0].data["identifier"], "ENG-1");
        assert_eq!(o.events[0].data["state"], "Done");
        assert_eq!(o.events[0].data["actor"], "Ada");
        assert_eq!(o.events[1].data["identifier"], "ENG-3");
        assert!(o.events[1].data.get("actor").is_none());
        assert_eq!(o.cursor.as_deref(), Some("2026-05-03T10:00:00.000Z"));
        assert_eq!(o.seen["u1"].0, "Done");
    }

    #[test]
    fn empty_answer_keeps_the_cursor() {
        let body = r#"{"data":{"viewer":{"assignedIssues":{"nodes":[]}}}}"#;
        let o = process(body, Some("2026-05-03T10:00:00.000Z"), Seen::new()).unwrap();
        assert!(o.events.is_empty());
        assert_eq!(o.cursor, None);
    }

    #[test]
    fn graphql_errors_and_bad_json_fail_the_poll() {
        let e = process(
            r#"{"errors":[{"message":"Authentication required"}]}"#,
            None,
            Seen::new(),
        );
        assert_eq!(e.unwrap_err(), "linear: Authentication required");
        assert!(process("<html>", None, Seen::new()).is_err());
        assert!(process(r#"{"data":null}"#, None, Seen::new()).is_err());
    }

    #[test]
    fn request_body_carries_the_cursor() {
        let b: Value =
            serde_json::from_str(&request_body(Some("2026-05-01T00:00:00.000Z"))).unwrap();
        assert_eq!(b["variables"]["since"], "2026-05-01T00:00:00.000Z");
        let b: Value = serde_json::from_str(&request_body(None)).unwrap();
        assert_eq!(b["variables"]["since"], EPOCH);
        assert!(b["query"].as_str().unwrap().contains("assignedIssues"));
    }

    #[test]
    fn seen_is_capped_and_round_trips() {
        let mut seen = Seen::new();
        for i in 0..(MAX_SEEN + 20) {
            seen.insert(
                format!("id{i:04}"),
                (
                    "Todo".into(),
                    format!("2026-01-01T00:{:02}:{:02}Z", i / 60, i % 60),
                ),
            );
        }
        let body = r#"{"data":{"viewer":{"assignedIssues":{"nodes":[]}}}}"#;
        let o = process(body, Some("c"), seen).unwrap();
        assert_eq!(o.seen.len(), MAX_SEEN);
        assert!(!o.seen.contains_key("id0000"));
        assert_eq!(seen_from_json(&seen_to_json(&o.seen)), o.seen);
        assert!(seen_from_json("not json").is_empty());
    }
}
