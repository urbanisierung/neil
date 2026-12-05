//! Cloud routines (scheduled tasks) as far as the `claude` CLI shows them without a token
//! (docs/design/cloud-routines.md): the sessions the account's scheduled tasks started
//! (`list_cloud_sessions {only_runs: true}`), grouped by `trigger_id`. Pure: request line,
//! answer parsing, verdict, grouping, links. The routine's own schedule, enabled state and next
//! run are not reachable this way; the UI links to claude.ai for them.

use crate::cloud_api::{self, CloudSession, ListAnswer, Unavailable};
use serde_json::{Value, json};

/// Runs older than this are dropped from the local cache.
pub const RETAIN_SECS: i64 = 30 * 24 * 3600;
/// Runs kept per routine.
pub const RUNS_PER_ROUTINE: usize = 20;
/// Runs kept per profile.
pub const RUNS_PER_PROFILE: usize = 500;
/// A cache older than this reads "stale".
pub const STALE_SECS: i64 = 15 * 60;

/// `list_cloud_sessions` with `only_runs`: the first page of the runs of scheduled tasks.
pub fn runs_request(request_id: &str) -> String {
    json!({
        "type": "control_request",
        "request_id": request_id,
        "request": {"subtype": "list_cloud_sessions", "only_runs": true},
    })
    .to_string()
}

/// What the CLI said about the runs request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunsAnswer {
    /// The runs (only rows that carry a `trigger_id`).
    Ok(Vec<CloudSession>),
    /// The CLI answered the plain list (no `only_runs` echo) or an error envelope: this CLI
    /// cannot list runs.
    Unsupported,
    Unavailable(Unavailable),
}

/// The runs answer in `line`, `None` when the line is not the answer to `request_id`.
pub fn parse_runs(line: &str, request_id: &str) -> Option<RunsAnswer> {
    let body = match cloud_api::response_for(line, request_id)? {
        Ok(b) => b,
        Err(()) => return Some(RunsAnswer::Unsupported),
    };
    let applied = body.get("only_runs").and_then(Value::as_bool) == Some(true);
    Some(match cloud_api::list_from(&body) {
        ListAnswer::Unavailable(u) => RunsAnswer::Unavailable(u),
        ListAnswer::Ok(_) if !applied => RunsAnswer::Unsupported,
        ListAnswer::Ok(p) => RunsAnswer::Ok(
            p.sessions
                .into_iter()
                .filter(|s| s.trigger_id.is_some())
                .collect(),
        ),
    })
}

/// One word for a run: `failed`, `waiting`, `running`, `ok`, `idle` or `unknown`.
pub fn verdict(s: &CloudSession) -> &'static str {
    match s.state() {
        "cloud_failed" => "failed",
        "cloud_waiting" => "waiting",
        "cloud_busy" => "running",
        "cloud_done" => "ok",
        "cloud_idle" if s.completed_at.is_some() => "ok",
        "cloud_idle" => "idle",
        _ => "unknown",
    }
}

/// A trigger id Neil uses in a link or a key: `trig_` and 8..=64 letters, digits, `_` or `-`.
pub fn valid_trigger_id(t: &str) -> bool {
    t.strip_prefix("trig_").is_some_and(|r| {
        (8..=64).contains(&r.len())
            && r.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    })
}

/// `https://claude.ai/code/routines/<trigger id>`, `None` for an id that is not valid.
pub fn routine_url(trigger_id: &str) -> Option<String> {
    valid_trigger_id(trigger_id).then(|| format!("https://claude.ai/code/routines/{trigger_id}"))
}

/// One run as the cache stores it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Run {
    pub profile: String,
    pub session_id: String,
    pub trigger_id: String,
    pub title: String,
    pub verdict: String,
    pub started: i64,
    pub ended: Option<i64>,
}

impl Run {
    /// The cache row of a listed run; `None` without a valid trigger id or a start time.
    pub fn of(profile: &str, s: &CloudSession) -> Option<Self> {
        let trigger = s.trigger_id.as_deref().filter(|t| valid_trigger_id(t))?;
        Some(Self {
            profile: profile.to_string(),
            session_id: s.id.clone(),
            trigger_id: trigger.to_string(),
            title: s.title.clone(),
            verdict: verdict(s).to_string(),
            started: s.created_at.or(s.last_event_at)?,
            ended: s.completed_at,
        })
    }

    /// The time a run is sorted and read by.
    pub fn at(&self) -> i64 {
        self.ended.unwrap_or(self.started)
    }
}

/// One routine: the runs of one trigger id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Routine {
    pub trigger_id: String,
    /// The newest run's title (or the trigger id when it has none).
    pub name: String,
    pub runs: usize,
    pub failed: usize,
    pub last_session: String,
    pub last_verdict: String,
    pub last_at: i64,
}

/// Routines of `runs`, the one with the newest run first.
pub fn group(runs: &[Run]) -> Vec<Routine> {
    let mut out: Vec<Routine> = vec![];
    let mut sorted: Vec<&Run> = runs.iter().collect();
    sorted.sort_by(|a, b| b.at().cmp(&a.at()).then(b.session_id.cmp(&a.session_id)));
    for r in sorted {
        if let Some(g) = out.iter_mut().find(|g| g.trigger_id == r.trigger_id) {
            g.runs += 1;
            g.failed += usize::from(r.verdict == "failed");
            continue;
        }
        out.push(Routine {
            trigger_id: r.trigger_id.clone(),
            name: if r.title.is_empty() {
                r.trigger_id.clone()
            } else {
                r.title.clone()
            },
            runs: 1,
            failed: usize::from(r.verdict == "failed"),
            last_session: r.session_id.clone(),
            last_verdict: r.verdict.clone(),
            last_at: r.at(),
        });
    }
    out
}

/// "updated 4m ago", "stale (2h ago)" or "never updated" for a cache read at `fetched_at`.
pub fn freshness(fetched_at: Option<i64>, now: i64) -> String {
    match fetched_at {
        None => "never updated".into(),
        Some(t) => {
            let age = (now - t).max(0);
            let ago = match age {
                0..60 => "just now".to_string(),
                60..3600 => format!("{}m ago", age / 60),
                3600..86400 => format!("{}h ago", age / 3600),
                _ => format!("{}d ago", age / 86400),
            };
            if age > STALE_SECS {
                format!("stale ({ago})")
            } else {
                format!("updated {ago}")
            }
        }
    }
}

/// One line for a status word (the drawer's "not available" reason).
pub fn status_hint(status: &str) -> &'static str {
    match status {
        "ok" => "",
        "unsupported" => "this `claude` version does not list routine runs; update it",
        "not_signed_in" => "not signed in: run `claude` and /login",
        "policy" => "your organization turned cloud sessions off",
        "provider" => "routines need a claude.ai login",
        _ => "the cloud service did not answer",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S1: &str = "session_01AAAAAAAAAAAAAAAAAAAAAA";
    const S2: &str = "session_01BBBBBBBBBBBBBBBBBBBBBB";

    fn answer(body: Value) -> String {
        json!({"type":"control_response","response":{"subtype":"success","request_id":"r1","response":body}})
            .to_string()
    }

    #[test]
    fn request_asks_only_runs() {
        let v: Value = serde_json::from_str(&runs_request("r1")).unwrap();
        assert_eq!(v["request"]["only_runs"], true);
        assert_eq!(v["request"]["subtype"], "list_cloud_sessions");
    }

    #[test]
    fn runs_need_the_echo_and_a_trigger() {
        let rows = json!([
            {"id": S1, "title": "Nightly deps", "trigger_id": "trig_01ABCDEFGH", "worker_status": "idle",
             "created_at": "2026-12-05T02:00:00Z", "completed_at": "2026-12-05T02:05:00Z",
             "summary": {"status_category": "failed"}},
            {"id": S2, "title": "plain", "worker_status": "idle"}
        ]);
        let ok = answer(json!({"status":"ok","sessions":rows,"only_runs":true}));
        let Some(RunsAnswer::Ok(runs)) = parse_runs(&ok, "r1") else {
            panic!()
        };
        assert_eq!(runs.len(), 1);
        assert_eq!(verdict(&runs[0]), "failed");
        let r = Run::of("default", &runs[0]).unwrap();
        assert_eq!(r.ended, Some(r.started + 300));
        // An old CLI answers the plain list: not mistaken for runs.
        let old = answer(json!({"status":"ok","sessions":rows}));
        assert_eq!(parse_runs(&old, "r1"), Some(RunsAnswer::Unsupported));
        let no = answer(json!({"status":"unavailable","reason":"not_signed_in"}));
        assert_eq!(
            parse_runs(&no, "r1"),
            Some(RunsAnswer::Unavailable(Unavailable::NotSignedIn))
        );
        assert_eq!(parse_runs(&ok, "other"), None);
    }

    #[test]
    fn trigger_ids_and_links_are_checked() {
        assert!(routine_url("trig_01ABCDEFGH").is_some());
        for bad in [
            "trig_short",
            "x_01ABCDEFGH",
            "trig_01ABC/../x",
            "trig_01ABCDEF GH",
        ] {
            assert!(routine_url(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn group_counts_and_takes_the_newest_run() {
        let run = |s: &str, t: &str, v: &str, at: i64| Run {
            session_id: s.into(),
            trigger_id: t.into(),
            title: format!("{t} title"),
            verdict: v.into(),
            started: at,
            ..Default::default()
        };
        let g = group(&[
            run("s1", "trig_A0000000", "ok", 10),
            run("s2", "trig_A0000000", "failed", 30),
            run("s3", "trig_B0000000", "ok", 20),
        ]);
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].trigger_id, "trig_A0000000");
        assert_eq!(
            (g[0].runs, g[0].failed, g[0].last_session.as_str()),
            (2, 1, "s2")
        );
        assert_eq!(g[1].last_verdict, "ok");
    }

    #[test]
    fn freshness_reads_stale_after_fifteen_minutes() {
        assert_eq!(freshness(None, 100), "never updated");
        assert_eq!(freshness(Some(1000), 1000 + 240), "updated 4m ago");
        assert_eq!(freshness(Some(0), 7200), "stale (2h ago)");
    }
}
