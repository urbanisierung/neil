//! Pure logic of the Buildkite connector: request URL, build list -> events, cursor.
//! No host calls here, so it is tested natively with canned JSON.
use serde_json::{Value, json};

pub const RUN_FAILED: &str = "buildkite.run_failed";
pub const RUN_PASSED: &str = "buildkite.run_passed";
const MAX_TEXT: usize = 200;

/// An event to emit: a declared kind and its data.
#[derive(Debug, Clone, PartialEq)]
pub struct Emit {
    pub kind: &'static str,
    pub data: Value,
}

#[derive(Debug, PartialEq)]
pub struct Outcome {
    pub events: Vec<Emit>,
    /// The next cursor (`None`: unchanged): the newest `finished_at` seen.
    pub cursor: Option<String>,
}

/// `finished_from` is inclusive and without a cursor the newest builds come back, which
/// the baseline in [`process`] only uses to find the cursor.
pub fn request_url(cursor: Option<&str>) -> String {
    let mut url = String::from("https://api.buildkite.com/v2/builds?per_page=50");
    if let Some(c) = cursor {
        url.push_str("&finished_from=");
        for b in c.bytes() {
            match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                    url.push(b as char)
                }
                _ => url.push_str(&format!("%{b:02X}")),
            }
        }
    }
    url
}

fn first_line(s: &str) -> String {
    s.lines()
        .next()
        .unwrap_or("")
        .chars()
        .take(MAX_TEXT)
        .collect()
}

/// Turn the build list into events. Without a cursor this is the baseline: nothing is
/// emitted, the cursor becomes the newest `finished_at`. With one, builds finished
/// strictly after it are emitted oldest first (`passed` and `failed` only; a canceled or
/// skipped build is not news).
pub fn process(body: &str, cursor: Option<&str>) -> Result<Outcome, String> {
    let v: Value = serde_json::from_str(body).map_err(|e| format!("bad json: {e}"))?;
    let builds = match &v {
        Value::Array(a) => a,
        Value::Object(o) => {
            let msg = o
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("not a build list");
            return Err(format!("buildkite: {}", first_line(msg)));
        }
        _ => return Err("buildkite: not a build list".into()),
    };
    let mut done: Vec<(&str, &Value)> = builds
        .iter()
        .filter_map(|b| Some((b.get("finished_at")?.as_str()?, b)))
        .collect();
    done.sort_by_key(|(t, _)| *t);
    let mut events = Vec::new();
    let mut next = cursor.map(String::from);
    for (finished, b) in done {
        if cursor.is_some_and(|c| finished <= c) {
            continue; // `finished_from` is inclusive: this one was already reported
        }
        if cursor.is_some() {
            let kind = match b["state"].as_str() {
                Some("failed") => RUN_FAILED,
                Some("passed") => RUN_PASSED,
                _ => "",
            };
            if !kind.is_empty() {
                let pipeline = b
                    .pointer("/pipeline/slug")
                    .or_else(|| b.pointer("/pipeline/name"))
                    .and_then(Value::as_str)
                    .unwrap_or("unknown");
                events.push(Emit {
                    kind,
                    data: json!({
                        "pipeline": pipeline,
                        "number": b["number"].as_u64().unwrap_or(0),
                        "branch": b["branch"].as_str().unwrap_or_default(),
                        "message": first_line(b["message"].as_str().unwrap_or_default()),
                        "url": b["web_url"].as_str().unwrap_or_default(),
                    }),
                });
            }
        }
        if next.as_deref().is_none_or(|c| finished > c) {
            next = Some(finished.to_string());
        }
    }
    let cursor = if next.as_deref() == cursor {
        None
    } else {
        next
    };
    Ok(Outcome { events, cursor })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUILDS: &str = r#"[
      {"number":12,"state":"passed","branch":"main","message":"Merge PR 9\n\nbody",
       "web_url":"https://buildkite.com/acme/api/builds/12","finished_at":"2026-05-02T10:00:05.100Z",
       "pipeline":{"slug":"api","name":"API"}},
      {"number":11,"state":"failed","branch":"fix/x","message":"Fix x",
       "web_url":"https://buildkite.com/acme/api/builds/11","finished_at":"2026-05-02T09:00:00.000Z",
       "pipeline":{"slug":"api","name":"API"}},
      {"number":10,"state":"canceled","branch":"main","message":"Oops",
       "web_url":"https://buildkite.com/acme/api/builds/10","finished_at":"2026-05-02T09:30:00.000Z",
       "pipeline":{"slug":"api"}},
      {"number":13,"state":"running","branch":"main","message":"Still going",
       "web_url":"https://buildkite.com/acme/api/builds/13","finished_at":null,
       "pipeline":{"slug":"api"}}]"#;

    #[test]
    fn baseline_emits_nothing_and_sets_the_cursor() {
        let o = process(BUILDS, None).unwrap();
        assert!(o.events.is_empty());
        assert_eq!(o.cursor.as_deref(), Some("2026-05-02T10:00:05.100Z"));
    }

    #[test]
    fn finished_builds_map_to_events_oldest_first() {
        let o = process(BUILDS, Some("2026-05-01T00:00:00.000Z")).unwrap();
        let kinds: Vec<_> = o.events.iter().map(|e| e.kind).collect();
        // The canceled and the running build are not events.
        assert_eq!(kinds, [RUN_FAILED, RUN_PASSED]);
        assert_eq!(
            o.events[0].data,
            json!({"pipeline":"api","number":11,"branch":"fix/x","message":"Fix x",
                   "url":"https://buildkite.com/acme/api/builds/11"})
        );
        assert_eq!(o.events[1].data["message"], "Merge PR 9");
        assert_eq!(o.cursor.as_deref(), Some("2026-05-02T10:00:05.100Z"));
    }

    #[test]
    fn the_inclusive_boundary_build_is_not_repeated() {
        let o = process(BUILDS, Some("2026-05-02T10:00:05.100Z")).unwrap();
        assert!(o.events.is_empty());
        assert_eq!(o.cursor, None);
        let o = process(BUILDS, Some("2026-05-02T09:00:00.000Z")).unwrap();
        assert_eq!(o.events.len(), 1);
        assert_eq!(o.events[0].data["number"], 12);
    }

    #[test]
    fn empty_list_keeps_the_cursor_and_errors_fail_the_poll() {
        assert_eq!(
            process("[]", Some("c")).unwrap(),
            Outcome {
                events: vec![],
                cursor: None
            }
        );
        let e = process(r#"{"message":"Authentication required"}"#, None).unwrap_err();
        assert_eq!(e, "buildkite: Authentication required");
        assert!(process("oops", None).is_err());
    }

    #[test]
    fn request_url_escapes_the_cursor() {
        assert_eq!(
            request_url(None),
            "https://api.buildkite.com/v2/builds?per_page=50"
        );
        assert_eq!(
            request_url(Some("2026-05-02T10:00:05.100Z")),
            "https://api.buildkite.com/v2/builds?per_page=50&finished_from=2026-05-02T10%3A00%3A05.100Z"
        );
    }
}
