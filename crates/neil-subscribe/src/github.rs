//! GitHub subscription: poll the repo Events API and failed Actions runs through
//! `gh api -i` with ETags (a 304 costs no rate limit) and emit `gh.*` events.
use crate::{Emitted, excerpt};
use neil_core::{RepoSlug, config::Subscription};
use neil_runner::{ApiPath, Etag, Exec, Runner, Shape};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// Status, `ETag` and body of a `gh api -i` reply.
#[derive(Debug, PartialEq, Eq)]
pub struct HttpReply<'a> {
    pub status: u16,
    pub etag: Option<String>,
    pub body: &'a str,
}

/// Parses `gh api -i` output: status line, headers (case-insensitive), blank line, body.
pub fn parse_http(out: &str) -> Result<HttpReply<'_>, String> {
    let mut lines = out.split_inclusive('\n');
    let first = lines.next().unwrap_or_default();
    let mut consumed = first.len();
    let status = first
        .strip_prefix("HTTP/")
        .and_then(|r| r.split_whitespace().nth(1))
        .and_then(|c| c.parse::<u16>().ok())
        .ok_or("no HTTP status line")?;
    let mut etag = None;
    for l in lines {
        consumed += l.len();
        let l = l.trim_end_matches(['\r', '\n']);
        if l.is_empty() {
            break;
        }
        if let Some((k, v)) = l.split_once(':')
            && k.eq_ignore_ascii_case("etag")
        {
            etag = Some(v.trim().to_string());
        }
    }
    Ok(HttpReply {
        status,
        etag,
        body: &out[consumed..],
    })
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoCursor {
    pub events_etag: Option<String>,
    pub last_event_id: Option<u64>,
    pub runs_etag: Option<String>,
    pub last_run_id: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GithubCursor {
    pub repos: BTreeMap<String, RepoCursor>,
}

fn s<'a>(v: &'a Value, path: &[&str]) -> &'a str {
    path.iter()
        .try_fold(v, |v, k| v.get(k))
        .and_then(Value::as_str)
        .unwrap_or_default()
}
fn id_of(v: &Value) -> Option<u64> {
    match v.get("id")? {
        Value::String(x) => x.parse().ok(),
        x => x.as_u64(),
    }
}
fn ignored(sub: &Subscription, actor: &str) -> bool {
    sub.ignore_authors
        .iter()
        .any(|a| a.eq_ignore_ascii_case(actor))
}
fn put(m: &mut Map<String, Value>, k: &str, v: &str) {
    if !v.is_empty() {
        m.insert(k.into(), v.into());
    }
}

fn map_event(sub: &Subscription, repo: &str, ev: &Value) -> Option<Emitted> {
    let p = ev.get("payload")?;
    let action = s(p, &["action"]);
    let pr = p.get("pull_request");
    let (name, subject) = match (s(ev, &["type"]), action) {
        ("PullRequestEvent", "opened") => ("pr_opened", pr),
        ("PullRequestEvent", "synchronize") => ("pr_updated", pr),
        ("PullRequestEvent", "closed") => {
            let merged = pr.and_then(|x| x.get("merged")).and_then(Value::as_bool);
            (
                if merged == Some(true) {
                    "pr_merged"
                } else {
                    "pr_closed"
                },
                pr,
            )
        }
        ("PullRequestEvent", "labeled") => ("label_added", pr),
        ("PullRequestEvent", "unlabeled") => ("label_removed", pr),
        ("PullRequestEvent", "review_requested") => ("review_requested", pr),
        ("PullRequestReviewEvent", "created") => ("review", pr),
        ("PullRequestReviewCommentEvent", "created") => ("comment", pr),
        ("IssueCommentEvent", "created") => ("comment", p.get("issue")),
        _ => return None,
    };
    let subject = subject?;
    let actor = s(ev, &["actor", "login"]);
    let label = s(p, &["label", "name"]);
    if !sub.wants(name)
        || ignored(sub, actor)
        || (name.starts_with("label_")
            && !sub.labels.is_empty()
            && !sub.labels.iter().any(|l| l.eq_ignore_ascii_case(label)))
    {
        return None;
    }
    let number = subject
        .get("number")
        .or_else(|| p.get("number"))
        .and_then(Value::as_u64)?;
    let mut d = Map::new();
    d.insert("sub".into(), sub.id.clone().into());
    d.insert("repo".into(), repo.into());
    d.insert("number".into(), number.into());
    d.insert("url".into(), s(subject, &["html_url"]).into());
    d.insert("title".into(), s(subject, &["title"]).into());
    d.insert("actor".into(), actor.into());
    d.insert("gh_id".into(), s(ev, &["id"]).into());
    if name.starts_with("label_") {
        d.insert("label".into(), label.into());
    }
    put(&mut d, "reviewer", s(p, &["requested_reviewer", "login"]));
    put(&mut d, "branch", s(subject, &["head", "ref"]));
    let body = match name {
        "review" => s(p, &["review", "body"]),
        "comment" => s(p, &["comment", "body"]),
        _ => "",
    };
    put(&mut d, "body", &excerpt(body, 500));
    if name == "review" {
        d.insert("state".into(), s(p, &["review", "state"]).into());
    }
    if name == "comment" {
        d.insert(
            "is_pr".into(),
            (pr.is_some() || subject.get("pull_request").is_some()).into(),
        );
    }
    Some(Emitted {
        kind: format!("gh.{name}"),
        data: Value::Object(d),
    })
}

/// Maps the repo Events API array (newest first) to events newer than `after`, oldest first.
pub fn map_repo_events(sub: &Subscription, repo: &str, events: &Value, after: u64) -> Vec<Emitted> {
    let mut v: Vec<(u64, Emitted)> = events
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| Some((id_of(e).filter(|i| *i > after)?, map_event(sub, repo, e)?)))
        .collect();
    v.sort_by_key(|(i, _)| *i);
    v.into_iter().map(|(_, e)| e).collect()
}

/// Maps failed Actions runs (`workflow_runs`, newest first) newer than `after`, oldest first.
pub fn map_failed_runs(sub: &Subscription, repo: &str, runs: &Value, after: u64) -> Vec<Emitted> {
    let mut v: Vec<(u64, Emitted)> = runs
        .get("workflow_runs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let id = id_of(r).filter(|i| *i > after)?;
            let actor = s(r, &["actor", "login"]);
            if !sub.wants("ci_failed") || ignored(sub, actor) {
                return None;
            }
            let run_url = s(r, &["html_url"]);
            let n = r
                .get("pull_requests")
                .and_then(Value::as_array)
                .and_then(|a| a.iter().find_map(|p| p.get("number")?.as_u64()));
            let mut d = json!({
                "sub": sub.id, "repo": repo, "run_id": id, "name": s(r, &["name"]),
                "branch": s(r, &["head_branch"]), "run_url": run_url, "actor": actor,
                "sha": s(r, &["head_sha"]),
                "url": n.map_or_else(|| run_url.to_string(), |n| format!("https://github.com/{repo}/pull/{n}")),
            });
            if let Some(n) = n {
                d["number"] = n.into();
            }
            Some((id, Emitted { kind: "gh.ci_failed".into(), data: d }))
        })
        .collect();
    v.sort_by_key(|(i, _)| *i);
    v.into_iter().map(|(_, e)| e).collect()
}

enum Fetched {
    NotModified,
    Fresh(Option<String>, Value),
}

async fn fetch<E: Exec>(
    runner: &Runner<E>,
    path: ApiPath,
    etag: Option<&String>,
) -> Result<Fetched, String> {
    let etag = etag.and_then(|e| Etag::new(e).ok());
    let o = runner
        .run(Shape::GhApiGet { path, etag })
        .await
        .map_err(|e| e.to_string())?;
    let r = parse_http(&o.stdout)?;
    match r.status {
        304 => Ok(Fetched::NotModified),
        200..=299 => {
            let v = serde_json::from_str(r.body).map_err(|e| format!("bad JSON: {e}"))?;
            Ok(Fetched::Fresh(r.etag, v))
        }
        c => Err(format!("HTTP {c}")),
    }
}

fn max_id(items: &Value) -> u64 {
    items
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(id_of)
        .max()
        .unwrap_or(0)
}

async fn poll_repo<E: Exec>(
    runner: &Runner<E>,
    sub: &Subscription,
    repo: &str,
    slug: RepoSlug,
    c: &mut RepoCursor,
    out: &mut Vec<Emitted>,
) -> Result<(), String> {
    if let Fetched::Fresh(etag, v) = fetch(
        runner,
        ApiPath::RepoEvents(slug.clone()),
        c.events_etag.as_ref(),
    )
    .await?
    {
        c.events_etag = etag;
        if let Some(after) = c.last_event_id {
            out.extend(map_repo_events(sub, repo, &v, after));
        }
        c.last_event_id = Some(max_id(&v).max(c.last_event_id.unwrap_or(0)));
    }
    if sub.wants("ci_failed")
        && let Fetched::Fresh(etag, v) =
            fetch(runner, ApiPath::FailedRuns(slug), c.runs_etag.as_ref()).await?
    {
        c.runs_etag = etag;
        let list = v.get("workflow_runs").unwrap_or(&Value::Null);
        if let Some(after) = c.last_run_id {
            out.extend(map_failed_runs(sub, repo, &v, after));
        }
        c.last_run_id = Some(max_id(list).max(c.last_run_id.unwrap_or(0)));
    }
    Ok(())
}

/// Polls every repo of `sub`. The first poll of a repo only sets its baseline. Returns
/// the new events and one `<repo>: <reason>` per failed repo (other repos still count).
pub async fn poll<E: Exec>(
    runner: &Runner<E>,
    sub: &Subscription,
    cur: &mut GithubCursor,
) -> (Vec<Emitted>, Vec<String>) {
    let (mut out, mut errs) = (vec![], vec![]);
    for repo in &sub.repos {
        let Ok(slug) = repo.parse::<RepoSlug>() else {
            errs.push(format!("{repo}: invalid repo"));
            continue;
        };
        let c = cur.repos.entry(repo.clone()).or_default();
        let mut got = vec![];
        match poll_repo(runner, sub, repo, slug, c, &mut got).await {
            Ok(()) => {}
            Err(e) => errs.push(format!("{repo}: {e}")),
        }
        out.extend(got);
    }
    (out, errs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_runner::redact::Redactor;
    use neil_runner::{MockExec, Output, RunnerPolicy};

    fn sub(extra: Value) -> Subscription {
        let mut v = json!({"id": "gh1", "kind": "github", "repos": ["acme/api"]});
        v.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        serde_json::from_value(v).unwrap()
    }
    fn pr(n: u64, merged: bool) -> Value {
        json!({"number": n, "html_url": format!("https://github.com/acme/api/pull/{n}"),
               "title": "Fix it", "merged": merged, "head": {"ref": "feat/x"}})
    }
    fn ev(id: &str, ty: &str, who: &str, payload: Value) -> Value {
        json!({"id": id, "type": ty, "actor": {"login": who}, "payload": payload})
    }
    fn kinds(e: &[Emitted]) -> Vec<&str> {
        e.iter().map(|x| x.kind.as_str()).collect()
    }

    #[test]
    fn parse_http_variants() {
        let r = parse_http("HTTP/2.0 304 Not Modified\r\nEtag: W/\"a1\"\r\n\r\n").unwrap();
        assert_eq!(
            (r.status, r.etag.as_deref(), r.body),
            (304, Some("W/\"a1\""), "")
        );
        let r = parse_http("HTTP/1.1 200 OK\nETAG: \"x\"\nContent-Type: a\n\n[1]\n").unwrap();
        assert_eq!(
            (r.status, r.etag.as_deref(), r.body),
            (200, Some("\"x\""), "[1]\n")
        );
        let r = parse_http("HTTP/2 200\r\nx: y\r\n\r\n{\"a\":\r\n1}").unwrap();
        assert_eq!(r.body, "{\"a\":\r\n1}");
        assert!(parse_http("[]").is_err());
        assert!(parse_http("").is_err());
    }

    #[test]
    fn maps_pr_events_oldest_first() {
        let events = json!([
            ev(
                "107",
                "PullRequestEvent",
                "bob",
                json!({"action": "closed", "number": 3, "pull_request": pr(3, true)})
            ),
            ev(
                "106",
                "PullRequestEvent",
                "bob",
                json!({"action": "closed", "pull_request": pr(4, false)})
            ),
            ev(
                "105",
                "PullRequestEvent",
                "bob",
                json!({"action": "synchronize", "pull_request": pr(3, false)})
            ),
            ev(
                "104",
                "PullRequestEvent",
                "bob",
                json!({"action": "review_requested", "pull_request": pr(3, false), "requested_reviewer": {"login": "eve"}})
            ),
            ev(
                "103",
                "PullRequestEvent",
                "bob",
                json!({"action": "opened", "pull_request": pr(3, false)})
            ),
            ev("102", "PushEvent", "bob", json!({})),
            ev(
                "101",
                "PullRequestEvent",
                "bob",
                json!({"action": "opened", "pull_request": pr(2, false)})
            ),
        ]);
        let out = map_repo_events(&sub(json!({})), "acme/api", &events, 101);
        assert_eq!(
            kinds(&out),
            [
                "gh.pr_opened",
                "gh.review_requested",
                "gh.pr_updated",
                "gh.pr_closed",
                "gh.pr_merged"
            ]
        );
        let d = &out[1].data;
        assert_eq!(d["reviewer"], "eve");
        assert_eq!(d["gh_id"], "104");
        assert_eq!(d["sub"], "gh1");
        assert_eq!(d["branch"], "feat/x");
        assert_eq!(d["url"], "https://github.com/acme/api/pull/3");
        assert_eq!(d["actor"], "bob");
        assert_eq!(d["number"], 3);
        assert_eq!(out[4].data["number"], 3);
    }

    #[test]
    fn maps_labels_reviews_comments() {
        let events = json!([
            ev(
                "5",
                "PullRequestReviewCommentEvent",
                "amy",
                json!({"action": "created", "pull_request": pr(3, false), "comment": {"body": "nit"}})
            ),
            ev(
                "4",
                "IssueCommentEvent",
                "amy",
                json!({"action": "created", "issue": {"number": 9, "title": "Bug", "html_url": "https://github.com/acme/api/issues/9"}, "comment": {"body": "x".repeat(600)}})
            ),
            ev(
                "3",
                "IssueCommentEvent",
                "amy",
                json!({"action": "created", "issue": {"number": 3, "title": "T", "html_url": "u", "pull_request": {}}, "comment": {"body": "hi"}})
            ),
            ev(
                "2",
                "PullRequestReviewEvent",
                "amy",
                json!({"action": "created", "pull_request": pr(3, false), "review": {"state": "approved", "body": "lgtm"}})
            ),
            ev(
                "1",
                "PullRequestEvent",
                "amy",
                json!({"action": "labeled", "pull_request": pr(3, false), "label": {"name": "Ready"}})
            ),
            ev(
                "0x",
                "PullRequestEvent",
                "amy",
                json!({"action": "unlabeled", "pull_request": pr(3, false), "label": {"name": "wip"}})
            ),
        ]);
        let out = map_repo_events(&sub(json!({})), "acme/api", &events, 0);
        assert_eq!(
            kinds(&out),
            [
                "gh.label_added",
                "gh.review",
                "gh.comment",
                "gh.comment",
                "gh.comment"
            ]
        );
        assert_eq!(out[0].data["label"], "Ready");
        assert_eq!(
            (out[1].data["state"].clone(), out[1].data["body"].clone()),
            ("approved".into(), "lgtm".into())
        );
        assert_eq!(out[2].data["is_pr"], true);
        assert_eq!(out[3].data["is_pr"], false);
        assert_eq!(out[3].data["url"], "https://github.com/acme/api/issues/9");
        assert_eq!(out[3].data["body"].as_str().unwrap().chars().count(), 501);
        assert_eq!(out[4].data["is_pr"], true);
        // only wip label, case-insensitive
        let only = sub(json!({"labels": ["READY"]}));
        let out = map_repo_events(&only, "acme/api", &events, 0);
        assert_eq!(out.iter().filter(|e| e.kind.contains("label")).count(), 1);
    }

    #[test]
    fn filters_and_defensive() {
        let events = json!([
            ev(
                "3",
                "PullRequestEvent",
                "Dependabot",
                json!({"action": "opened", "pull_request": pr(1, false)})
            ),
            ev("2", "PullRequestEvent", "bob", json!({"action": "opened"})),
            ev(
                "1",
                "PullRequestEvent",
                "bob",
                json!({"action": "closed", "pull_request": {"number": 8}})
            ),
            json!({"id": "0"}),
            json!(7),
            json!({"type": "PullRequestEvent"}),
        ]);
        let ign = sub(json!({"ignore_authors": ["dependabot"]}));
        assert_eq!(
            kinds(&map_repo_events(&ign, "acme/api", &events, 0)),
            ["gh.pr_closed"]
        );
        let only = sub(json!({"events": ["pr_merged"]}));
        assert!(map_repo_events(&only, "acme/api", &events, 0).is_empty());
        assert!(map_repo_events(&only, "acme/api", &json!({}), 0).is_empty());
    }

    fn runs() -> Value {
        json!({"workflow_runs": [
            {"id": 12, "name": "CI", "head_branch": "main", "head_sha": "abc", "html_url": "https://github.com/acme/api/actions/runs/12", "actor": {"login": "bob"}, "pull_requests": []},
            {"id": 11, "name": "CI", "head_branch": "feat/x", "head_sha": "def", "html_url": "https://github.com/acme/api/actions/runs/11", "actor": {"login": "bot"}, "pull_requests": [{"number": 5}]},
            {"id": 10, "name": "Old", "html_url": "u", "actor": {"login": "bob"}},
        ]})
    }

    #[test]
    fn maps_failed_runs() {
        let out = map_failed_runs(&sub(json!({})), "acme/api", &runs(), 10);
        assert_eq!(kinds(&out), ["gh.ci_failed", "gh.ci_failed"]);
        let (a, b) = (&out[0].data, &out[1].data);
        assert_eq!(a["run_id"], 11);
        assert_eq!(a["number"], 5);
        assert_eq!(a["url"], "https://github.com/acme/api/pull/5");
        assert_eq!(a["run_url"], "https://github.com/acme/api/actions/runs/11");
        assert_eq!(
            (a["branch"].clone(), a["sha"].clone(), a["name"].clone()),
            ("feat/x".into(), "def".into(), "CI".into())
        );
        assert_eq!(b["url"], b["run_url"]);
        assert!(b.get("number").is_none());
        let ign = sub(json!({"ignore_authors": ["BOT"]}));
        assert_eq!(map_failed_runs(&ign, "acme/api", &runs(), 10).len(), 1);
        assert!(map_failed_runs(&sub(json!({})), "acme/api", &json!({}), 0).is_empty());
    }

    fn reply(mock: &MockExec, head: &str, body: &Value) {
        mock.ok("gh_api_get", &format!("{head}\r\n\r\n{body}"));
    }

    fn runner() -> Runner<MockExec> {
        Runner::new(
            MockExec::new(),
            RunnerPolicy::default(),
            Redactor::default(),
        )
    }

    #[tokio::test]
    async fn poll_baseline_then_new_then_304() {
        let r = runner();
        let m = r.exec();
        let s = sub(json!({"events": ["pr_opened", "ci_failed"]}));
        let opened = |id: &str| {
            ev(
                id,
                "PullRequestEvent",
                "bob",
                json!({"action": "opened", "pull_request": pr(3, false)}),
            )
        };
        // poll 1: baseline for events and runs
        reply(
            m,
            "HTTP/2.0 200 OK\r\nEtag: W/\"e1\"",
            &json!([opened("50")]),
        );
        reply(m, "HTTP/2.0 200 OK\r\nEtag: \"r1\"", &runs());
        let mut more = runs();
        more["workflow_runs"].as_array_mut().unwrap().insert(
            0,
            json!({"id": 13, "name": "CI", "html_url": "u", "actor": {"login": "bob"}}),
        );
        reply(
            m,
            "HTTP/2.0 200 OK\r\nEtag: W/\"e2\"",
            &json!([opened("51"), opened("50")]),
        );
        reply(m, "HTTP/2.0 200 OK\r\nEtag: \"r2\"", &more);
        m.script(
            "gh_api_get",
            Ok(Output {
                code: 1,
                stdout: "HTTP/2.0 304 Not Modified\r\n\r\n".into(),
                stderr: "gh: HTTP 304".into(),
            }),
        );
        let mut cur = GithubCursor::default();
        let (out, errs) = poll(&r, &s, &mut cur).await;
        assert!(out.is_empty() && errs.is_empty());
        let c = &cur.repos["acme/api"];
        assert_eq!((c.last_event_id, c.last_run_id), (Some(50), Some(12)));
        assert_eq!(
            (c.events_etag.as_deref(), c.runs_etag.as_deref()),
            (Some("W/\"e1\""), Some("\"r1\""))
        );
        // poll 2: new event + new run
        let (out, errs) = poll(&r, &s, &mut cur).await;
        assert!(errs.is_empty());
        assert_eq!(kinds(&out), ["gh.pr_opened", "gh.ci_failed"]);
        assert_eq!(cur.repos["acme/api"].last_event_id, Some(51));
        // the second call sent the stored etag
        let calls = m.calls();
        assert!(
            calls[2]
                .argv()
                .contains(&"If-None-Match: W/\"e1\"".to_string())
        );
        assert!(
            calls[3]
                .argv()
                .contains(&"If-None-Match: \"r1\"".to_string())
        );
        // poll 3: 304s change nothing
        let before = cur.clone();
        let (out, errs) = poll(&r, &s, &mut cur).await;
        assert!(out.is_empty() && errs.is_empty());
        assert_eq!(cur, before);
        // cursor round-trips
        let back: GithubCursor =
            serde_json::from_str(&serde_json::to_string(&cur).unwrap()).unwrap();
        assert_eq!(back, cur);
    }

    #[tokio::test]
    async fn poll_collects_errors_per_repo() {
        let r = runner();
        let s = sub(json!({"repos": ["acme/gone", "acme/api"], "events": ["pr_opened"]}));
        r.exec().script(
            "gh_api_get",
            Ok(Output {
                code: 1,
                stdout: "HTTP/2.0 404 Not Found\r\n\r\n{}".into(),
                stderr: String::new(),
            }),
        );
        r.exec().ok("gh_api_get", "HTTP/2.0 200 OK\r\n\r\n[]");
        let mut cur = GithubCursor::default();
        let (out, errs) = poll(&r, &s, &mut cur).await;
        assert!(out.is_empty());
        assert_eq!(errs, ["acme/gone: HTTP 404"]);
        assert_eq!(cur.repos["acme/api"].last_event_id, Some(0));
    }
}
