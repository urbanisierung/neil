//! Review loop poller, Copilot side (docs/research/round-3-plan.md §2.2, rules H23 to H29).
//!
//! * Leader instance only (H24): every other instance reads the rows and writes nothing.
//! * One read per PR at most every [`FLOOR`]; a conditional `GET pulls/{n}` (ETag) skips the
//!   review read while nothing changed (a forced full read every [`FULL_EVERY`]).
//! * [`neil_github::loop_flow::next`] decides; this module only performs the steps. Each
//!   outward step is taken in `loop_step` (compare-and-set, H24) before it runs, so a second
//!   instance or a retry never writes twice.
//! * Manual by default: without a key a loop never writes, unless `auto_copilot` is on and the
//!   bot identity is verified from `gh` JSON (H26).
//! * Everything runs on tokio tasks and blocking jobs; nothing here touches the UI thread.
use crate::wire::Wire;
use neil_core::config::Repo;
use neil_core::config::review_loop::ReviewLoopCfg;
use neil_core::review_loop::{Finding, FindingSource, LoopState, SessionPort, Step};
use neil_core::{NewEvent, PrRef, RepoSlug};
use neil_github::copilot::{self, RequestResult, RoundVerdict};
use neil_github::loop_flow::{self, Facts, Key, SessionFact};
use neil_runner::shape::{ApiPath, Etag};
use neil_runner::{Exec, Runner, Shape, WriteJournal, WriteOutcome};
use neil_storage::{Db, LoopRow};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const TICK: Duration = Duration::from_secs(15);
/// Shortest time between two reads of one PR (plan §2.2: 60 s floor).
pub(crate) const FLOOR: i64 = 60;
/// A full read even when the ETag says nothing changed.
pub(crate) const FULL_EVERY: i64 = 600;
/// Brief limit (bytes) handed to `pr_task::gather` and the Slack wrapper.
const BRIEF_MAX: usize = 4000;

fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

/// Per-PR poll memory of this instance (not stored: a restart reads once more).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Seen {
    pub etag: Option<String>,
    pub polled: i64,
    pub full: i64,
}

pub(crate) type SeenMap = Mutex<HashMap<(String, u64), Seen>>;

/// True when a PR may be read now.
pub(crate) fn due(seen: Option<&Seen>, at: i64) -> bool {
    seen.is_none_or(|s| at - s.polled >= FLOOR)
}

/// HTTP status of a `gh api -i` answer.
fn status_of(raw: &str) -> Option<u16> {
    raw.lines().next()?.split_whitespace().nth(1)?.parse().ok()
}

/// What one tick did (for events, notifications and tests).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TickOut {
    pub from: Option<LoopState>,
    pub to: Option<LoopState>,
    /// Steps performed, with their outcome text.
    pub steps: Vec<(Step, String)>,
    /// Nothing changed upstream (ETag 304): no review read.
    pub skipped: bool,
}

/// The inputs one tick needs; generic so tests drive it with `MockExec`, an in-memory `Db`
/// and `MockSession`.
pub(crate) struct Ctx<'a, E: Exec> {
    pub runner: &'a Runner<E>,
    pub db: &'a Db,
    pub cfg: &'a ReviewLoopCfg,
    pub repo: Option<&'a Repo>,
    pub session: Arc<dyn SessionPort>,
    pub journal: &'a dyn WriteJournal,
    pub redactor: &'a neil_runner::Redactor,
}

/// Runs a storage call on a blocking job (never on a runtime worker).
async fn db_job<T: Send + 'static>(
    db: &Db,
    f: impl FnOnce(&Db) -> neil_storage::Result<T> + Send + 'static,
) -> Result<T, String> {
    let db = db.clone();
    tokio::task::spawn_blocking(neil_core::task::blocking(move || f(&db)))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

fn slug(row: &LoopRow) -> Result<PrRef, String> {
    let repo: RepoSlug = row.repo.parse().map_err(|_| "bad repository".to_string())?;
    Ok(PrRef {
        repo,
        number: row.pr,
    })
}

async fn session_fact(port: Arc<dyn SessionPort>, id: Option<String>) -> SessionFact {
    let Some(id) = id else {
        return SessionFact::Unknown;
    };
    let idle = tokio::task::spawn_blocking(neil_core::task::blocking(move || port.is_idle(&id)))
        .await
        .ok()
        .flatten();
    match idle {
        Some(true) => SessionFact::Idle,
        Some(false) => SessionFact::Busy,
        None => SessionFact::Unknown,
    }
}

/// Reads the PR (ETag-gated unless `force`) and returns its review rounds; `Ok(None)` when
/// the PR did not change since the last read.
async fn read_rounds<E: Exec>(
    c: &Ctx<'_, E>,
    pr: &PrRef,
    seen: &mut Seen,
    at: i64,
    force: bool,
) -> Result<Option<copilot::ReviewRounds>, String> {
    seen.polled = at;
    if !force && at - seen.full < FULL_EVERY {
        let etag = seen.etag.as_deref().and_then(|e| Etag::new(e).ok());
        let o = c
            .runner
            .run(Shape::GhApiGet {
                path: ApiPath::Pull(pr.repo.clone(), pr.number),
                etag,
            })
            .await
            .map_err(|e| e.to_string())?;
        match status_of(&o.stdout) {
            Some(304) => return Ok(None),
            Some(200..=299) => {
                seen.etag = neil_core::cloud_discovery::http_header(&o.stdout, "etag");
            }
            Some(s) => return Err(format!("GitHub answered HTTP {s}")),
            None => return Err("no HTTP reply".into()),
        }
    }
    seen.full = at;
    let o = c
        .runner
        .run(Shape::GhPrReviewRounds {
            repo: pr.repo.clone(),
            number: pr.number,
        })
        .await
        .map_err(|e| e.to_string())?;
    copilot::parse_rounds(&o.stdout, &c.cfg.bot_logins).map(Some)
}

/// Refuses a loop on a PR that is not open or not the signed-in user's (H25).
pub(crate) async fn check_start<E: Exec>(c: &Ctx<'_, E>, pr: &PrRef) -> Result<(), String> {
    let o = c
        .runner
        .run(Shape::GhPrReviewRounds {
            repo: pr.repo.clone(),
            number: pr.number,
        })
        .await
        .map_err(|e| e.to_string())?;
    let r = copilot::parse_rounds(&o.stdout, &c.cfg.bot_logins)?;
    if !r.open {
        return Err("pull request is not open".into());
    }
    if !copilot::mine(&r) {
        return Err("not your pull request".into());
    }
    Ok(())
}

/// One tick for one loop row. Reads, decides, performs the keyed steps and saves the row
/// with compare-and-set on its old state.
pub(crate) async fn tick<E: Exec>(
    c: &Ctx<'_, E>,
    mut row: LoopRow,
    key: Option<Key>,
    seen: &mut Seen,
    at: i64,
) -> Result<TickOut, String> {
    let mut out = TickOut::default();
    if row.state.is_final() && key.is_none() {
        return Ok(out);
    }
    let pr = slug(&row)?;
    let rounds = match read_rounds(c, &pr, seen, at, key.is_some()).await {
        Ok(Some(r)) => r,
        Ok(None) => {
            out.skipped = true;
            return Ok(out);
        }
        Err(e) => {
            // `gh` failed: show it on the row, keep the state (a later tick retries).
            let old = row.state;
            row.last_error = e.clone();
            let _ = db_job(c.db, move |d| d.loop_save(&row, old, at)).await;
            return Err(e);
        }
    };
    let verdict = copilot::verdict(&rounds);
    let facts = Facts {
        open: rounds.open,
        mine: copilot::mine(&rounds),
        head: rounds.head.clone(),
        prev_head: row.head_sha.clone(),
        verdict,
        round: row.round.max(copilot::rounds_seen(&rounds)),
        max_rounds: c.cfg.max_rounds,
        session: session_fact(c.session.clone(), row.session_id.clone()).await,
        auto_copilot: c.cfg.auto_copilot,
        bots_verified: !c.cfg.bot_logins.is_empty(),
        slack: c.cfg.channel.is_some(),
        key,
    };
    let old = row.state;
    let (mut next, steps) = loop_flow::next(old, &facts);
    row.round = facts.round;
    row.head_sha = rounds.head.clone();
    if let RoundVerdict::Findings { review, comments } = verdict {
        row.findings = vec![Finding {
            source: FindingSource::Copilot,
            author: rounds
                .bot_reviews
                .iter()
                .find(|r| r.id == review)
                .map(|r| r.login.clone())
                .unwrap_or_default(),
            path: String::new(),
            line: 0,
            text: format!("{comments} inline comment(s) in review {review}"),
        }];
    }
    let mut error = String::new();
    for step in steps {
        // H24: the key is taken before the write; a taken key means another instance or an
        // earlier tick did it already.
        let (r, n, h) = (row.repo.clone(), row.pr, row.head_sha.clone());
        let took = db_job(c.db, move |d| d.loop_step_take(&r, n, &h, step, at)).await?;
        if !took {
            out.steps.push((step, "already taken".into()));
            continue;
        }
        let res = match step {
            Step::CopilotRequest => request_copilot(c, &pr, &row.head_sha).await,
            Step::Brief => send_brief(c, &pr, &row).await,
            // Slack steps belong to lane tui17-thread.
            _ => Ok("not handled here".into()),
        };
        match res {
            Ok(m) => {
                if step == Step::CopilotRequest {
                    row.round += 1;
                }
                out.steps.push((step, m));
            }
            Err(StepErr::Capped(m)) => {
                next = LoopState::Capped;
                error = m.clone();
                out.steps.push((step, m));
            }
            Err(StepErr::Failed(m)) => {
                error = m.clone();
                out.steps.push((step, m));
            }
        }
    }
    row.state = next;
    row.last_error = error;
    let saved = db_job(c.db, move |d| d.loop_save(&row, old, at)).await?;
    if !saved {
        return Err("loop row changed meanwhile".into());
    }
    out.from = Some(old);
    out.to = Some(next);
    Ok(out)
}

enum StepErr {
    Capped(String),
    Failed(String),
}

async fn request_copilot<E: Exec>(
    c: &Ctx<'_, E>,
    pr: &PrRef,
    head: &str,
) -> Result<String, StepErr> {
    let repo = c
        .repo
        .ok_or_else(|| StepErr::Failed("repository not configured".into()))?;
    let op = copilot::request_op(repo, pr, head, &c.cfg.bot_logins).map_err(StepErr::Failed)?;
    match c.runner.write(op, c.journal).await {
        WriteOutcome::Verified => Ok("requested".into()),
        WriteOutcome::NeedsHuman { reason } => Err(StepErr::Failed(reason)),
        WriteOutcome::Failed { reason } => match copilot::classify_request(&reason) {
            RequestResult::Requested => Ok("already requested".into()),
            RequestResult::Capped(m) => Err(StepErr::Capped(m)),
            RequestResult::Failed(m) => Err(StepErr::Failed(m)),
        },
    }
}

async fn send_brief<E: Exec>(c: &Ctx<'_, E>, pr: &PrRef, row: &LoopRow) -> Result<String, StepErr> {
    let sid = (row.session_id.clone())
        .ok_or_else(|| StepErr::Failed("no session for this loop".into()))?;
    let slack: Vec<Finding> = (row.findings.iter())
        .filter(|f| f.source == FindingSource::Slack)
        .cloned()
        .collect();
    let brief = if slack.is_empty() {
        neil_github::pr_task::gather(
            c.runner,
            c.redactor,
            pr,
            neil_github::pr_task::PrTaskKind::AddressReview,
            BRIEF_MAX,
        )
        .await
        .map_err(|e| StepErr::Failed(e.to_string()))?
    } else {
        loop_flow::slack_brief(&slack, c.redactor, BRIEF_MAX)
    };
    let port = c.session.clone();
    tokio::task::spawn_blocking(neil_core::task::blocking(move || {
        port.send_brief(&sid, &brief)
    }))
    .await
    .map_err(|e| StepErr::Failed(e.to_string()))?
    .map(|()| "sent".into())
    .map_err(|e| match e {
        neil_core::review_loop::PortError::Capped(m) => StepErr::Capped(m),
        neil_core::review_loop::PortError::Failed(m) => StepErr::Failed(m),
    })
}

/// States worth an OS notification when entered.
pub(crate) fn notify_on(s: LoopState) -> bool {
    matches!(
        s,
        LoopState::CopilotFindings
            | LoopState::CopilotClean
            | LoopState::Done
            | LoopState::Capped
            | LoopState::Unknown
    )
}

fn emit(w: &Wire, row: &LoopRow, kind: &str, data: serde_json::Value, at: i64) {
    let sid = row
        .session_id
        .as_deref()
        .and_then(|s| s.parse().ok())
        .or_else(|| w.db.sub_host(at).ok());
    let Some(session_id) = sid else { return };
    let e = crate::source::redacted(NewEvent {
        session_id,
        kind: kind.into(),
        data,
    });
    if let Ok(ev) = w.db.append_event(&e, at) {
        w.bus.publish(ev);
    }
}

fn report(w: &Wire, row: &LoopRow, out: &TickOut, at: i64) {
    let id = format!("{}#{}", row.repo, row.pr);
    for (step, m) in &out.steps {
        let d = serde_json::json!({"repo": row.repo, "pr": row.pr, "step": step.as_str(), "outcome": m});
        emit(w, row, "loop.step", d, at);
    }
    let (Some(from), Some(to)) = (out.from, out.to) else {
        return;
    };
    if from == to {
        return;
    }
    let d = serde_json::json!({"repo": row.repo, "pr": row.pr, "from": from.as_str(), "to": to.as_str()});
    emit(w, row, "loop.state", d, at);
    if notify_on(to) {
        let r = neil_bridge::NotifyRequest::new(
            neil_bridge::NotifyKind::ReviewLoop,
            "Review loop",
            format!("{id}: {to}"),
        );
        let _ = neil_bridge::send_notification(&r);
    }
    neil_core::activity::data_changed();
}

/// The journal for the Copilot request write (same store as the other PR writes).
async fn journal(db: &Db) -> Option<neil_workflow::History> {
    let db = db.clone();
    tokio::task::spawn_blocking(neil_core::task::blocking(move || {
        neil_workflow::History::new(db).ok()
    }))
    .await
    .ok()
    .flatten()
}

fn repo_cfg<'a>(w: &'a Wire, repo: &str) -> Option<&'a Repo> {
    w.cfg.repos.iter().find(|r| r.slug.as_str() == repo)
}

async fn run_one(
    w: &Arc<Wire>,
    port: Arc<dyn SessionPort>,
    seen: &SeenMap,
    row: LoopRow,
    key: Option<Key>,
) -> Result<TickOut, String> {
    let at = now();
    let Some(j) = journal(&w.db).await else {
        return Err("write journal unavailable".into());
    };
    let c = Ctx {
        runner: &w.runner,
        db: &w.db,
        cfg: &w.cfg.review_loop,
        repo: repo_cfg(w, &row.repo),
        session: port,
        journal: &j,
        redactor: crate::subscribe::redactor(),
    };
    let k = (row.repo.clone(), row.pr);
    let mut s = seen
        .lock()
        .map(|m| m.get(&k).cloned())
        .ok()
        .flatten()
        .unwrap_or_default();
    let res = tick(&c, row.clone(), key, &mut s, at).await;
    if let Ok(mut m) = seen.lock() {
        m.insert(k, s);
    }
    if let Ok(out) = &res {
        let w2 = w.clone();
        let (row, out) = (row, out.clone());
        let _ = tokio::task::spawn_blocking(neil_core::task::blocking(move || {
            report(&w2, &row, &out, at)
        }))
        .await;
    }
    res
}

fn port(w: &Arc<Wire>) -> Arc<dyn SessionPort> {
    Arc::new(neil_orchestrator::loop_send::LoopSender::new(
        w.orchestrator.clone(),
        w.db.clone(),
        tokio::runtime::Handle::current(),
    ))
}

static SEEN: std::sync::LazyLock<SeenMap> = std::sync::LazyLock::new(Default::default);

fn allowed(w: &Wire) -> Result<(), String> {
    if !w.cfg.review_loop.enabled {
        return Err("review loop is off ([review_loop] enabled)".into());
    }
    if !neil_core::instance::is_leader(None) {
        return Err("another Neil instance leads the review loop".into());
    }
    Ok(())
}

/// Starts a loop on an own, open PR. For the loop row and `neil` commands; run from a job.
// Called by the review queue lens (`hub::review_queue`), which needs `app-handle`.
#[cfg_attr(not(feature = "app-handle"), allow(dead_code))]
pub async fn start(
    w: &Arc<Wire>,
    repo: &str,
    pr: u64,
    session_id: Option<&str>,
) -> Result<bool, String> {
    allowed(w)?;
    let p = PrRef {
        repo: repo.parse().map_err(|_| "bad repository".to_string())?,
        number: pr,
    };
    let Some(j) = journal(&w.db).await else {
        return Err("write journal unavailable".into());
    };
    let c = Ctx {
        runner: &w.runner,
        db: &w.db,
        cfg: &w.cfg.review_loop,
        repo: repo_cfg(w, repo),
        session: port(w),
        journal: &j,
        redactor: crate::subscribe::redactor(),
    };
    check_start(&c, &p).await?;
    let (repo, sid, at) = (repo.to_string(), session_id.map(str::to_string), now());
    db_job(&w.db, move |d| d.loop_start(&repo, pr, sid.as_deref(), at)).await
}

/// A key on the loop row (manual mode). Runs one tick with the key; run from a job.
// Called by the review queue lens (`hub::review_queue`), which needs `app-handle`.
#[cfg_attr(not(feature = "app-handle"), allow(dead_code))]
pub async fn press(w: &Arc<Wire>, repo: &str, pr: u64, key: Key) -> Result<LoopState, String> {
    allowed(w)?;
    let r = repo.to_string();
    if key == Key::Stop {
        db_job(&w.db, move |d| d.loop_stop(&r, pr)).await?;
        return Ok(LoopState::Done);
    }
    let row = (db_job(&w.db, move |d| d.loop_get(&r, pr)).await?)
        .ok_or_else(|| "no loop on this pull request".to_string())?;
    let out = run_one(w, port(w), &SEEN, row.clone(), Some(key)).await?;
    Ok(out.to.unwrap_or(row.state))
}

pub fn spawn_review_loop(w: &Arc<Wire>, stop: CancellationToken) {
    if !w.cfg.review_loop.enabled {
        return;
    }
    let w = w.clone();
    tokio::spawn(neil_core::task::boxed(async move {
        let mut tick = tokio::time::interval(TICK);
        loop {
            tokio::select! {
                _ = stop.cancelled() => return,
                _ = tick.tick() => {}
            }
            if !neil_core::instance::is_leader(None) {
                continue;
            }
            let Ok(rows) = db_job(&w.db, |d| d.loops()).await else {
                continue;
            };
            let p = port(&w);
            for row in rows.into_iter().filter(|r| !r.state.is_final()) {
                if stop.is_cancelled() {
                    return;
                }
                let k = (row.repo.clone(), row.pr);
                let d = SEEN.lock().map(|m| due(m.get(&k), now())).unwrap_or(false);
                if d {
                    let _ = run_one(&w, p.clone(), &SEEN, row, None).await;
                }
            }
        }
    }));
}

#[cfg(test)]
mod tests;
