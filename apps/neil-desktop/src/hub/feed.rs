//! Feed view: the events subscriptions recorded (plan 3 §3.4). Read from the subscription
//! host session's `session_events`, which were redacted when they were written; nothing here
//! adds a path around that. The read watermark (`feed.read_upto`) is read from `ui_kv`; the
//! window writes it back through `Cmd::HubKv`.
use super::HubCtx;
use neil_core::Event as Stored;
use neil_ui::chart::ChartSource;
use neil_ui::registry::ViewId;
use neil_ui::updates::RunResult;
use neil_ui::views::feed::{Data, Event, READ_KEY, SubInfo};
use serde_json::Value;
use std::sync::{Arc, Weak};
use std::time::Duration;

/// Event kinds the installed plugins declare (`[[emits]]` of their manifests), read from the
/// registry under the data dir. A plugin that is broken or missing adds nothing: the Feed
/// never waits on, or fails because of, a plugin.
pub(crate) fn declared(ctx: &HubCtx) -> Vec<neil_plugin::manifest::EmitDecl> {
    declared_in(&crate::wire::data_dir(&ctx.cfg).join("plugins"))
}

fn declared_in(root: &std::path::Path) -> Vec<neil_plugin::manifest::EmitDecl> {
    neil_plugin::Registry::open(root)
        .list()
        .unwrap_or_default()
        .into_iter()
        .flat_map(|p| p.manifest.emits)
        .collect()
}

/// Kinds the Feed shows: `gh.*` (one per GitHub event name), `claude.message`, the
/// subscription status events and the kinds installed plugins declare.
pub(crate) fn kinds(decls: &[neil_plugin::manifest::EmitDecl]) -> Vec<String> {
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
    // `<plugin>.metric` events feed the charts, not the list.
    v.extend(
        decls
            .iter()
            .filter(|d| !d.kind.ends_with(".metric"))
            .map(|d| d.kind.clone()),
    );
    v
}

fn recent(ctx: &HubCtx, limit: usize) -> Vec<Stored> {
    let k = kinds(&declared(ctx));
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
    let runs = neil_workflow::History::new(ctx.db.clone())
        .and_then(|h| h.runs(None, 5))
        .unwrap_or_default()
        .iter()
        .map(|r| format!("{}|{}", r.id, r.status))
        .collect::<Vec<_>>()
        .join(";");
    format!("{max};{};{subs};{runs}", super::charts::metric_max_id(ctx))
}

/// Looks for new events every [`POLL`] and tells the window; ends with the hub.
pub fn spawn(ctx: &Arc<HubCtx>) {
    let ctx: Weak<HubCtx> = Arc::downgrade(ctx);
    let task = move || {
        let mut last = ctx.upgrade().map(|c| signature(&c));
        // A tiny runtime only to wait on `activity::sleep` (backs off while the window is not
        // in front, wakes at once on return); plain sleep if it cannot be built.
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .ok();
        loop {
            match &rt {
                Some(rt) => rt.block_on(neil_core::activity::sleep(POLL)),
                None => std::thread::sleep(POLL),
            }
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
pub(crate) fn compose(e: &Stored, decls: &[neil_plugin::manifest::EmitDecl]) -> (String, String) {
    let d = &e.data;
    if let Some(decl) = decls.iter().find(|x| x.kind == e.kind) {
        return compose_plugin(e, &decl.label);
    }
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

/// A plugin event: the declared label, then the first of `identifier` / `number` / `key`;
/// the body holds the usual text fields and a few short facts. All of it is plugin text:
/// plain data, cut by the view, never a command.
fn compose_plugin(e: &Stored, label: &str) -> (String, String) {
    let d = &e.data;
    let id = ["identifier", "number", "key"]
        .iter()
        .find_map(|k| match d.get(*k)? {
            Value::String(s) if !s.is_empty() => Some(s.clone()),
            Value::Number(n) => Some(format!("#{n}")),
            _ => None,
        });
    let title = match id {
        Some(i) => format!("{label} {i}"),
        None => label.to_string(),
    };
    let mut lines: Vec<String> = ["title", "pipeline", "message", "body", "text"]
        .iter()
        .map(|k| text(d, k).to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let facts: Vec<String> = ["state", "branch", "actor"]
        .iter()
        .filter_map(|k| {
            Some(format!(
                "{k}: {}",
                Some(text(d, k)).filter(|s| !s.is_empty())?
            ))
        })
        .collect();
    if !facts.is_empty() {
        lines.push(facts.join(" · "));
    }
    (title, lines.join("\n"))
}

/// The https link of a plugin event, from the field its `[[emits]]` names (`url_field`).
/// Anything that is not a plain https URL is dropped. It is shown as text, never opened.
fn link(e: &Stored, decls: &[neil_plugin::manifest::EmitDecl]) -> Option<String> {
    let f = decls
        .iter()
        .find(|x| x.kind == e.kind)?
        .url_field
        .as_deref()?;
    let u = text(&e.data, f);
    (u.starts_with("https://") && u.len() <= 500 && !u.chars().any(|c| c.is_control() || c == ' '))
        .then(|| u.to_string())
}

fn event(e: &Stored, decls: &[neil_plugin::manifest::EmitDecl]) -> Event {
    let (title, detail) = compose(e, decls);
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
        link: link(e, decls),
    }
}

/// The view's data now. Called on a blocking thread.
pub fn load(ctx: &HubCtx) -> Data {
    let at = now();
    let host = ctx.db.sub_host(at).ok();
    let decls = declared(ctx);
    let stored: Vec<Stored> = recent(ctx, LIMIT)
        .into_iter()
        .filter(|e| host.as_ref().is_none_or(|h| e.session_id == *h))
        .collect();
    let events = stored.iter().map(|e| event(e, &decls)).collect();
    let charts = super::charts::FeedEvents {
        ctx,
        ts: stored.iter().map(|e| e.ts.unix_timestamp()).collect(),
    }
    .charts();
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
    let kv = |k: &str| {
        ctx.db
            .ui_kv_get(k)
            .ok()
            .flatten()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0)
    };
    Data {
        events,
        subs,
        read_upto: kv(READ_KEY),
        now: at,
        utc_offset: utc_offset(),
        charts,
        runs: runs(ctx),
        wf_read_upto: kv(neil_ui::updates::WF_READ_KEY),
        routines: routines(ctx, kv(neil_ui::routines::READ_KEY)),
    }
}

/// The cached runs of the claude login's scheduled tasks (docs/design/cloud-routines.md), each
/// with the Neil row that follows its session. Titles are redacted again here.
fn routines(ctx: &HubCtx, read_upto: i64) -> neil_ui::routines::Data {
    let runs = ctx
        .db
        .routine_runs(None, neil_ui::routines::MAX_RUNS)
        .unwrap_or_default()
        .into_iter()
        .map(|mut run| {
            run.title = ctx.redactor.redact(&run.title);
            let local = ctx
                .db
                .find_by_cloud_session_id(&run.session_id)
                .ok()
                .flatten()
                .map(|r| r.id.to_string());
            neil_ui::routines::RoutineRun { run, local }
        })
        .collect();
    let fetches = ctx.db.routine_fetches().unwrap_or_default();
    // Any profile that answered wins over one that could not; then the newest.
    let best = fetches.iter().max_by_key(|(_, at, st)| (st == "ok", *at));
    neil_ui::routines::Data {
        runs,
        fetched_at: best.map(|b| b.1),
        status: best.map(|b| b.2.clone()).unwrap_or_default(),
        read_upto,
    }
}

/// The newest workflow runs with their result (Updates drawer, inspector): at most
/// [`neil_ui::updates::MAX_RUNS`], one `wf_steps` read each. Everything is redacted here.
fn runs(ctx: &HubCtx) -> Vec<RunResult> {
    let Ok(h) = neil_workflow::History::new(ctx.db.clone()) else {
        return vec![];
    };
    h.runs(None, neil_ui::updates::MAX_RUNS)
        .unwrap_or_default()
        .into_iter()
        .map(|r| {
            let steps = h.steps(&r.id).unwrap_or_default();
            run_result(&ctx.redactor, r, &steps)
        })
        .collect()
}

/// One run row and its steps as the window shows it.
pub(crate) fn run_result(
    red: &neil_runner::Redactor,
    r: neil_workflow::history::RunRow,
    steps: &[neil_workflow::history::StepRow],
) -> RunResult {
    let mut sessions: Vec<String> = steps
        .iter()
        .filter_map(|s| s.outputs.as_ref()?.get("session_id")?.as_str())
        .map(str::to_string)
        .collect();
    sessions.dedup();
    let error = r
        .error
        .clone()
        .or_else(|| steps.iter().rev().find_map(|s| s.error.clone()))
        .filter(|e| !e.is_empty())
        .map(|e| red.redact(&e));
    let summary = steps
        .iter()
        .rev()
        .find_map(|s| s.outputs.as_ref().and_then(Value::as_object))
        .map(|o| {
            o.iter()
                .filter(|(k, _)| !matches!(k.as_str(), "session_id" | "exit_code"))
                .filter_map(|(k, v)| match v {
                    Value::String(x) => Some(format!("{k}: {x}")),
                    Value::Number(n) => Some(format!("{k}: {n}")),
                    Value::Bool(b) => Some(format!("{k}: {b}")),
                    _ => None,
                })
                .take(neil_ui::updates::DETAIL_LINES)
                .collect::<Vec<_>>()
                .join("\n")
        })
        .map(|x| red.redact(&x))
        .unwrap_or_default();
    RunResult {
        id: r.id,
        workflow: r.workflow,
        trigger: r.trigger,
        status: if r.dry_run && r.status == "ok" {
            "dry-run".into()
        } else {
            r.status
        },
        started: r.started,
        ended: r.ended,
        error,
        summary,
        sessions,
        steps: (steps.iter())
            .map(|s| neil_ui::updates::RunStep {
                id: s
                    .step_id
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(60)
                    .collect(),
                status: s.status.clone(),
            })
            .collect(),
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
    fn a_run_result_names_its_sessions_and_hides_secrets() {
        use neil_workflow::history::{RunRow, StepRow};
        let step = |id: &str, out: Value, err: Option<&str>| StepRow {
            step_id: id.into(),
            attempt: 1,
            status: "ok".into(),
            started: 1,
            ended: Some(2),
            outputs: Some(out),
            error: err.map(String::from),
        };
        let r = run_result(
            &neil_runner::Redactor::default(),
            RunRow {
                id: "run-1".into(),
                workflow: "nightly-docs".into(),
                trigger: "schedule".into(),
                status: "failed".into(),
                dry_run: false,
                started: 10,
                ended: Some(20),
                error: None,
            },
            &[
                step(
                    "write",
                    json!({"session_id": "s-9", "status": "done"}),
                    None,
                ),
                step(
                    "publish",
                    json!({"pages": 3, "note": "key ghp_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}),
                    Some("token ghp_bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb rejected"),
                ),
            ],
        );
        assert_eq!(r.sessions, ["s-9"]);
        assert!(r.summary.contains("pages: 3"), "{}", r.summary);
        assert!(!r.summary.contains("ghp_aaaa"), "{}", r.summary);
        let e = r.error.unwrap();
        assert!(e.contains("rejected") && !e.contains("ghp_bbbb"), "{e}");
    }

    #[test]
    fn a_github_event_keeps_its_source_and_shows_text_as_data() {
        let e = event(
            &stored(
                "gh.review",
                json!({"sub": "api-prs", "repo": "acme/api", "number": 482, "actor": "sam",
                   "title": "Cap backoff", "body": "see https://x.example <b>hi</b>",
                   "url": "https://evil.example/not-used"}),
            ),
            &[],
        );
        assert_eq!(e.title, "review #482");
        assert_eq!((e.repo.as_deref(), e.number), (Some("acme/api"), Some(482)));
        assert!(e.detail.contains("https://x.example <b>hi</b>"));
        assert_eq!(e.sub, "api-prs");
    }

    #[test]
    fn status_and_claude_events_have_no_source() {
        let f = event(
            &stored("sub.failed", json!({"sub": "s", "error": "boom"})),
            &[],
        );
        assert_eq!((f.title.as_str(), f.detail.as_str()), ("failed", "boom"));
        assert!(f.repo.is_none() && f.number.is_none());
        let m = event(
            &stored(
                "claude.message",
                json!({"sub": "s", "author": "ann", "target": "#ops", "text": "hi"}),
            ),
            &[],
        );
        assert_eq!(m.title, "ann in #ops");
    }

    #[test]
    fn kinds_cover_every_github_event_name() {
        let k = kinds(&[]);
        assert!(k.contains(&"gh.pr_merged".to_string()) && k.contains(&"sub.failed".to_string()));
    }

    fn decl(kind: &str, url: Option<&str>) -> neil_plugin::manifest::EmitDecl {
        neil_plugin::manifest::EmitDecl {
            kind: kind.into(),
            label: "Issue assigned".into(),
            url_field: url.map(str::to_string),
        }
    }

    #[test]
    fn a_declared_plugin_kind_is_listed_and_labelled() {
        let d = [decl("linear.issue_assigned", Some("url"))];
        assert!(kinds(&d).contains(&"linear.issue_assigned".to_string()));
        let e = event(
            &stored(
                "linear.issue_assigned",
                json!({"sub": "lin", "identifier": "ENG-4", "title": "Fix login",
                       "state": "Todo", "url": "https://linear.app/x/issue/ENG-4"}),
            ),
            &d,
        );
        assert_eq!(e.title, "Issue assigned ENG-4");
        assert_eq!(e.detail, "Fix login\nstate: Todo");
        assert_eq!(e.link.as_deref(), Some("https://linear.app/x/issue/ENG-4"));
        assert!(e.repo.is_none() && e.number.is_none());
    }

    #[test]
    fn a_plugin_link_must_be_a_plain_https_url() {
        let d = [decl("p.k", Some("url"))];
        for bad in [
            "http://x.example",
            "javascript:alert(1)",
            "https://a b",
            "https://x\u{1b}[31m",
        ] {
            assert!(
                event(&stored("p.k", json!({"url": bad})), &d)
                    .link
                    .is_none(),
                "{bad}"
            );
        }
        // No `url_field` declared: nothing is read.
        let none = [decl("p.k", None)];
        assert!(
            event(&stored("p.k", json!({"url": "https://ok.example"})), &none)
                .link
                .is_none()
        );
    }

    #[test]
    fn an_undeclared_plugin_kind_is_not_composed_as_github() {
        let (t, _) = compose(&stored("zzz.thing", json!({})), &[]);
        assert!(!t.is_empty());
        assert!(declared_in(std::path::Path::new("/nonexistent/neil-plugins")).is_empty());
    }
}
