//! Event sources. `github_pr` is real; the generic engine is a v0.4 stub.
use crate::wire::Wire;
use async_trait::async_trait;
use neil_core::{NewEvent, PrRef, RepoSlug, SessionId};
use neil_github::{GhClient, GhError, PrSnapshot, pr_refs_in, to_tracker_event};
use neil_rules::Rules;
use neil_runner::{BranchName, CloudSessionRef, Exec, RunnerError};
use neil_storage::{Db, PrTrackerRow, SessionFilter, SessionRow};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

#[derive(Debug, thiserror::Error)]
pub enum SourceError {
    #[error("not supported: {0}")]
    NotSupported(&'static str),
    #[error("{0}")]
    Failed(String),
}

#[async_trait]
pub trait Source: Send + Sync {
    fn id(&self) -> &str;
    async fn poll(&self) -> Result<Vec<NewEvent>, SourceError>;
}

/// Most `gh` snapshots in flight at once.
const PR_POLL_CONCURRENCY: usize = 4;
/// Per-PR bound for one snapshot (`gh pr view` + `gh pr checks`); the runner's own
/// 60 s limit is per command and would let one hung `gh` hold a whole tick.
const PR_POLL_TIMEOUT: Duration = Duration::from_secs(20);
/// Branch lookup back-off: first retry after this, doubling up to `LOOKUP_MAX_WAIT`.
const LOOKUP_FIRST_WAIT: i64 = 60;
const LOOKUP_MAX_WAIT: i64 = 30 * 60;

/// What the PR source remembers between ticks (in memory only).
#[derive(Default)]
pub struct PollState {
    /// Last error per tracked PR (`repo`, number): `pr.poll_failed` only when it changes.
    errors: HashMap<(String, u64), String>,
    /// `gh` is unusable (missing / no login): reported once until a call succeeds.
    gh_down: Option<&'static str>,
    /// Per session: last event id already scanned for PR links.
    scanned: HashMap<SessionId, i64>,
    /// Per local session: `gh pr list --head` back-off for its checkout's branch.
    lookups: HashMap<SessionId, Lookup>,
    /// Per cloud session: the status commit last turned into an event.
    cloud_status: HashMap<SessionId, String>,
    /// Cloud sessions whose status branch Neil already tried to delete (once per run).
    cloud_deleted: HashSet<SessionId>,
}

struct Lookup {
    branch: String,
    next_at: i64,
    wait: i64,
}

/// Refreshes tracked PRs (`pr_trackers`), feeds `FlowEngine`, emits `pr.*` events.
///
/// PRs are registered (discovery) only from exact data: a
/// `https://github.com/<owner>/<repo>/pull/<n>` link for the session's own repository in
/// the session's recorded events (a cloud session's screen gives `session.pr_url`), or the open PR whose head is the branch checked out in a
/// local session's working directory. A PR already tracked by another session is never
/// taken over.
pub struct GithubPrSource<E: Exec> {
    pub id: String,
    pub gh: GhClient<E>,
    pub db: Db,
    /// The rules in effect (they follow a config applied in place).
    pub rules: Arc<dyn Fn() -> Arc<Rules> + Send + Sync>,
    pub now: Arc<dyn Fn() -> i64 + Send + Sync>,
    /// Bound for one PR snapshot.
    pub call_timeout: Duration,
    pub state: Mutex<PollState>,
}

impl<E: Exec> GithubPrSource<E> {
    pub fn new(
        id: String,
        gh: GhClient<E>,
        db: Db,
        rules: Arc<dyn Fn() -> Arc<Rules> + Send + Sync>,
        now: Arc<dyn Fn() -> i64 + Send + Sync>,
    ) -> Self {
        Self {
            id,
            gh,
            db,
            rules,
            now,
            call_timeout: PR_POLL_TIMEOUT,
            state: Mutex::default(),
        }
    }

    fn st(&self) -> std::sync::MutexGuard<'_, PollState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn pr_key(repo: &str, number: u64) -> (String, u64) {
    (repo.to_ascii_lowercase(), number)
}

/// Every string in an event's data (nested).
fn strings<'a>(v: &'a serde_json::Value, out: &mut Vec<&'a str>) {
    match v {
        serde_json::Value::String(s) => out.push(s),
        serde_json::Value::Array(a) => a.iter().for_each(|v| strings(v, out)),
        serde_json::Value::Object(m) => m.values().for_each(|v| strings(v, out)),
        _ => {}
    }
}

/// Branch checked out in `dir` (`.git` directory or worktree `gitdir:` file). `None` when
/// detached, unreadable, or `main` / `master` (a session's own PR is never from those).
fn checkout_branch(dir: &Path) -> Option<String> {
    let git = dir.join(".git");
    let head = if git.is_dir() {
        git.join("HEAD")
    } else {
        let f = std::fs::read_to_string(&git).ok()?;
        let p = PathBuf::from(f.trim().strip_prefix("gitdir:")?.trim());
        if p.is_relative() { dir.join(p) } else { p }.join("HEAD")
    };
    let h = std::fs::read_to_string(head).ok()?;
    let b = h.trim().strip_prefix("ref: refs/heads/")?;
    (!matches!(b, "main" | "master")).then(|| b.to_string())
}

/// Session states in which a cloud session's status branch is read.
const CLOUD_WATCHED: [&str; 4] = ["in_cloud", "cloud_busy", "cloud_idle", "cloud_pr"];

impl<E: Exec + 'static> GithubPrSource<E> {
    async fn git(&self, shape: neil_runner::Shape) -> Option<String> {
        let run = self.gh.runner().run(shape);
        let Ok(Ok(o)) = tokio::time::timeout(self.call_timeout, run).await else {
            return None;
        };
        Some(o.stdout)
    }

    /// Live status of cloud sessions from the temporary branch their hook pushes
    /// (`neil_core::cloud_hook`, docs/CLOUD_FOLLOW.md): one `git ls-remote` per checkout per
    /// poll; a branch whose commit changed is fetched (that ref only) and `status.json` read.
    /// A change becomes `session.cloud_status` (states `cloud_busy` / `cloud_idle` /
    /// `cloud_done`, with the subagents and child cloud sessions). The branch is deleted once
    /// the session is done or archived. Failures (no network, no hook, no login) are silent.
    async fn cloud_statuses(&self, sessions: &[SessionRow]) -> Vec<NewEvent> {
        use neil_runner::{SafeDir, Shape, shape::CommitSha};
        type Watched<'a> = Vec<(&'a SessionRow, CloudSessionRef, String)>;
        let mut by_dir: Vec<(SafeDir, Watched)> = vec![];
        for s in sessions {
            let (Some(csid), Some(dir)) = (s.cloud_session_id.as_deref(), s.work_dir.as_deref())
            else {
                continue;
            };
            let archived = s.archived_at.is_some();
            if s.location != "cloud"
                || !(archived
                    || CLOUD_WATCHED.contains(&s.state.as_str())
                    || s.state == "cloud_done")
            {
                continue;
            }
            let (Ok(session), Some(id)) = (
                CloudSessionRef::new(csid),
                neil_core::cloud_hook::ref_id(csid),
            ) else {
                continue;
            };
            let dir = Path::new(dir);
            let Ok(dir) = SafeDir::new(dir, &[dir.to_path_buf()]) else {
                continue;
            };
            match by_dir.iter_mut().find(|(d, _)| *d == dir) {
                Some((_, v)) => v.push((s, session, id.to_string())),
                None => by_dir.push((dir, vec![(s, session, id.to_string())])),
            }
        }
        let mut out = vec![];
        for (dir, group) in by_dir {
            let Some(listing) = self
                .git(Shape::GitLsRemoteStatus { dir: dir.clone() })
                .await
            else {
                continue;
            };
            let listed = neil_core::cloud_hook::parse_ls_remote(&listing);
            for (s, session, id) in group {
                let Some((_, sha)) = listed.iter().find(|(i, _)| *i == id) else {
                    continue;
                };
                let finished = s.archived_at.is_some() || s.state == "cloud_done";
                let mut done = finished;
                if !finished {
                    let last = self.st().cloud_status.get(&s.id).cloned();
                    if last.as_deref() != Some(sha.as_str()) {
                        self.st().cloud_status.insert(s.id.clone(), sha.clone());
                        let Ok(commit) = CommitSha::new(sha) else {
                            continue;
                        };
                        let fetched = self
                            .git(Shape::GitFetchStatus {
                                dir: dir.clone(),
                                session: session.clone(),
                            })
                            .await;
                        let json = match fetched {
                            Some(_) => {
                                self.git(Shape::GitCatStatus {
                                    dir: dir.clone(),
                                    commit,
                                })
                                .await
                            }
                            None => None,
                        };
                        let Some(st) = json
                            .as_deref()
                            .and_then(neil_core::cloud_hook::parse_status)
                        else {
                            continue;
                        };
                        // after a restart: only a change from what the session already shows
                        if last.is_some() || s.state != format!("cloud_{}", st.state) {
                            out.push(NewEvent {
                                session_id: s.id.clone(),
                                kind: "session.cloud_status".into(),
                                data: serde_json::json!({
                                    "state": st.state,
                                    "subagents": st.subagents,
                                    "children": st.children,
                                }),
                            });
                        }
                        done = st.state == "done";
                    }
                }
                if done && self.st().cloud_deleted.insert(s.id.clone()) {
                    let _ = self
                        .git(Shape::GitDeleteStatus {
                            dir: dir.clone(),
                            session,
                        })
                        .await;
                }
            }
        }
        out
    }

    /// New PR links (session's own repository only) in events not scanned yet.
    fn linked_prs(&self, s: &SessionRow, repo: &str) -> Result<Vec<PrRef>, SourceError> {
        let after = self.st().scanned.get(&s.id).copied().unwrap_or(0);
        let evs = self
            .db
            .events_since(&s.id, after)
            .map_err(|e| SourceError::Failed(e.to_string()))?;
        let mut out: Vec<PrRef> = vec![];
        for e in &evs {
            let mut texts = vec![];
            strings(&e.data, &mut texts);
            for pr in texts.into_iter().flat_map(pr_refs_in) {
                if pr.repo.as_str().eq_ignore_ascii_case(repo) && !out.contains(&pr) {
                    out.push(pr);
                }
            }
        }
        if let Some(last) = evs.last() {
            self.st().scanned.insert(s.id.clone(), last.id);
        }
        Ok(out)
    }

    /// The PR of a cloud session: one whose text mentions its claude.ai id (the session's
    /// PR links back to `claude.ai/code/<id>`), rate limited per session like `branch_pr`.
    async fn cloud_pr(&self, s: &SessionRow, repo: &RepoSlug) -> Option<PrRef> {
        if s.location != "cloud" || self.st().gh_down.is_some() {
            return None;
        }
        let csid = CloudSessionRef::new(s.cloud_session_id.as_deref()?).ok()?;
        let key = csid.to_string();
        self.rate_limited(s, key, self.gh.find_session_pr(repo, &csid), repo)
            .await
    }

    /// The open PR for a local session's checked-out branch, rate limited per session.
    async fn branch_pr(&self, s: &SessionRow, repo: &RepoSlug) -> Option<PrRef> {
        if s.location != "local" || self.st().gh_down.is_some() {
            return None;
        }
        let branch = checkout_branch(Path::new(s.work_dir.as_deref()?))?;
        let head = BranchName::new(&branch).ok()?;
        self.rate_limited(s, branch, self.gh.find_pr(repo, &head), repo)
            .await
    }

    /// Run lookup `find` for session `s` unless its back-off (keyed by `branch`) says wait.
    async fn rate_limited(
        &self,
        s: &SessionRow,
        branch: String,
        find: impl std::future::Future<Output = Result<Option<u64>, GhError>>,
        repo: &RepoSlug,
    ) -> Option<PrRef> {
        let now = (self.now)();
        {
            let mut st = self.st();
            let l = st.lookups.entry(s.id.clone()).or_insert(Lookup {
                branch: branch.clone(),
                next_at: now,
                wait: 0,
            });
            if l.branch != branch {
                *l = Lookup {
                    branch,
                    next_at: now,
                    wait: 0,
                };
            }
            if now < l.next_at {
                return None;
            }
        }
        let found = tokio::time::timeout(self.call_timeout, find)
            .await
            .unwrap_or(Err(GhError::Runner(RunnerError::Timeout)));
        let mut st = self.st();
        if let Err(e) = &found
            && let Some(why) = e.unavailable()
        {
            st.gh_down.get_or_insert(why);
        }
        let l = st.lookups.get_mut(&s.id)?;
        match found {
            Ok(Some(number)) => {
                st.lookups.remove(&s.id);
                Some(PrRef {
                    repo: repo.clone(),
                    number,
                })
            }
            _ => {
                l.wait = (l.wait * 2).clamp(LOOKUP_FIRST_WAIT, LOOKUP_MAX_WAIT);
                l.next_at = now + l.wait;
                None
            }
        }
    }
}

#[async_trait]
impl<E: Exec + 'static> Source for GithubPrSource<E> {
    fn id(&self) -> &str {
        &self.id
    }
    async fn poll(&self) -> Result<Vec<NewEvent>, SourceError> {
        let fail = |e: &dyn std::fmt::Display| SourceError::Failed(e.to_string());
        let mut out = vec![];
        let sessions = self
            .db
            .list_sessions(SessionFilter::default())
            .map_err(|e| fail(&e))?;
        let mut tracked: Vec<PrTrackerRow> = vec![];
        for s in &sessions {
            tracked.extend(self.db.prs_for(&s.id).map_err(|e| fail(&e))?);
        }
        let mut known: HashSet<(String, u64)> =
            tracked.iter().map(|r| pr_key(&r.repo, r.number)).collect();

        // Discovery: register PRs found from exact data; the first snapshot below then
        // emits `pr.seen` (no previous snapshot).
        for s in &sessions {
            let Some(repo) = s.repo.as_deref().and_then(|r| r.parse::<RepoSlug>().ok()) else {
                continue;
            };
            let mut found = self.linked_prs(s, repo.as_str())?;
            let has_pr = tracked.iter().any(|r| r.session_id == s.id);
            if found.is_empty()
                && !has_pr
                && let Some(pr) = self.branch_pr(s, &repo).await
            {
                found.push(pr);
            }
            if found.is_empty()
                && !has_pr
                && let Some(pr) = self.cloud_pr(s, &repo).await
            {
                found.push(pr);
            }
            for pr in found {
                if !known.insert(pr_key(pr.repo.as_str(), pr.number)) {
                    continue;
                }
                let row = PrTrackerRow {
                    session_id: s.id.clone(),
                    repo: pr.repo.to_string(),
                    number: pr.number,
                    stage: String::new(),
                    problems: serde_json::json!([]),
                    snapshot: serde_json::json!({}),
                    updated_at: (self.now)(),
                };
                self.db.upsert_pr(&row).map_err(|e| fail(&e))?;
                if s.location == "cloud" {
                    // The cloud session's result is back (state `cloud_pr`, notifies).
                    out.push(NewEvent {
                        session_id: s.id.clone(),
                        kind: "session.cloud_pr".into(),
                        data: serde_json::json!({
                            "pr": pr.number,
                            "url": format!("https://github.com/{}/pull/{}", pr.repo, pr.number),
                        }),
                    });
                }
                tracked.push(row);
            }
        }

        // archived sessions too: their status branch is deleted
        let all = self
            .db
            .list_sessions(SessionFilter {
                include_archived: true,
                ..SessionFilter::default()
            })
            .map_err(|e| fail(&e))?;
        out.extend(self.cloud_statuses(&all).await);

        // Snapshots: bounded concurrency, bounded time per PR.
        let runner = self.gh.runner().clone();
        let sem = Arc::new(tokio::sync::Semaphore::new(PR_POLL_CONCURRENCY));
        let mut jobs = tokio::task::JoinSet::new();
        for (i, row) in tracked.iter().enumerate() {
            let Ok(repo) = row.repo.parse() else { continue };
            let pr = PrRef {
                repo,
                number: row.number,
            };
            let (runner, sem, limit) = (runner.clone(), sem.clone(), self.call_timeout);
            jobs.spawn(async move {
                let _permit = sem.acquire_owned().await;
                let gh = GhClient::new(runner);
                let r = tokio::time::timeout(limit, gh.snapshot(&pr))
                    .await
                    .unwrap_or(Err(GhError::Runner(RunnerError::Timeout)));
                (i, r)
            });
        }
        let mut results: Vec<Option<Result<PrSnapshot, GhError>>> =
            (0..tracked.len()).map(|_| None).collect();
        while let Some(j) = jobs.join_next().await {
            if let Ok((i, r)) = j {
                results[i] = Some(r);
            }
        }

        for (row, r) in tracked.into_iter().zip(results) {
            let Some(r) = r else { continue };
            let key = pr_key(&row.repo, row.number);
            let cur = match r {
                Ok(c) => c,
                Err(e) => {
                    let mut st = self.st();
                    if let Some(why) = e.unavailable() {
                        // Not this PR's problem: say it once, not per PR per tick.
                        if st.gh_down.is_none() {
                            st.gh_down = Some(why);
                            out.push(NewEvent {
                                session_id: row.session_id.clone(),
                                kind: "pr.gh_unavailable".into(),
                                data: serde_json::json!({ "error": why }),
                            });
                        }
                        continue;
                    }
                    let msg = e.to_string();
                    if st.errors.get(&key) != Some(&msg) {
                        st.errors.insert(key, msg.clone());
                        out.push(NewEvent {
                            session_id: row.session_id.clone(),
                            kind: "pr.poll_failed".into(),
                            data: serde_json::json!({ "pr": row.number, "error": msg }),
                        });
                    }
                    continue;
                }
            };
            {
                let mut st = self.st();
                st.gh_down = None;
                if st.errors.remove(&key).is_some() {
                    out.push(NewEvent {
                        session_id: row.session_id.clone(),
                        kind: "pr.poll_recovered".into(),
                        data: serde_json::json!({ "pr": row.number }),
                    });
                }
            }
            let prev: Option<PrSnapshot> = serde_json::from_value(row.snapshot.clone()).ok();
            for (kind, data) in to_tracker_event(prev.as_ref(), &cur) {
                out.push(NewEvent {
                    session_id: row.session_id.clone(),
                    kind,
                    data,
                });
            }
            let subject = serde_json::to_value(&cur).map_err(|e| fail(&e))?;
            let f = (self.rules)().flows.evaluate("pr", &subject).ok();
            let stage = match f.as_ref() {
                Some(f) => f.stage.clone(),
                None if row.stage.is_empty() => cur.state.to_ascii_lowercase(),
                None => row.stage.clone(),
            };
            self.db
                .upsert_pr(&PrTrackerRow {
                    stage,
                    problems: serde_json::json!(
                        f.map(|f| f
                            .problems
                            .iter()
                            .map(|p| p.name.clone())
                            .collect::<Vec<_>>())
                            .unwrap_or_default()
                    ),
                    snapshot: subject,
                    updated_at: (self.now)(),
                    ..row
                })
                .map_err(|e| fail(&e))?;
        }
        Ok(out)
    }
}

/// v0.4 generic source engine.
pub struct GenericSource(pub String);

#[async_trait]
impl Source for GenericSource {
    fn id(&self) -> &str {
        &self.0
    }
    async fn poll(&self) -> Result<Vec<NewEvent>, SourceError> {
        Err(SourceError::NotSupported("generic source engine: v0.4"))
    }
}

/// Poll every configured source forever; events are appended + published on the bus.
/// Only `github_pr` is active; other kinds log once and stop (v0.4).
pub fn spawn_all(w: &Arc<Wire>, stop: CancellationToken) {
    for s in &w.cfg.source {
        let src: Box<dyn Source> = if s.kind == "github_pr" {
            Box::new(GithubPrSource::new(
                s.id.clone(),
                GhClient::new(w.runner.clone()),
                w.db.clone(),
                {
                    let o = w.orchestrator.clone();
                    Arc::new(move || o.rules())
                },
                Arc::new(|| time::OffsetDateTime::now_utc().unix_timestamp()),
            ))
        } else {
            Box::new(GenericSource(s.id.clone()))
        };
        let (w, stop, every) = (
            w.clone(),
            stop.clone(),
            Duration::from_secs(s.every_secs.max(1)),
        );
        tokio::spawn(async move {
            loop {
                match src.poll().await {
                    Ok(evs) => {
                        let now = time::OffsetDateTime::now_utc().unix_timestamp();
                        for e in evs {
                            let e = redacted(e);
                            if let Ok(ev) = w.db.append_event(&e, now) {
                                w.bus.publish(ev);
                            }
                        }
                    }
                    Err(SourceError::NotSupported(m)) => {
                        tracing::warn!("source {}: {m}", src.id());
                        return;
                    }
                    Err(e) => tracing::warn!("source {}: {e}", src.id()),
                }
                tokio::select! { _ = stop.cancelled() => return, _ = tokio::time::sleep(every) => {} }
            }
        });
    }
}

/// Source events skip `Orchestrator::emit`, so they get its redaction here: error text and
/// GitHub-derived fields are stored and broadcast only after masking.
pub(crate) fn redacted(mut e: NewEvent) -> NewEvent {
    static R: std::sync::LazyLock<neil_runner::Redactor> =
        std::sync::LazyLock::new(neil_runner::Redactor::default);
    R.redact_json(&mut e.data);
    e
}

#[cfg(test)]
mod tests {
    #[test]
    fn source_events_are_redacted_before_storage() {
        let e = redacted(NewEvent {
            session_id: SessionId::new(),
            kind: "pr.poll_failed".into(),
            data: serde_json::json!({ "pr": 1, "error": "gh: bad credentials ghp_abcdefghijklmnop0123" }),
        });
        let t = e.data.to_string();
        assert!(!t.contains("ghp_abcdefghijklmnop0123"), "{t}");
        assert!(t.contains("[REDACTED]"), "{t}");
        assert_eq!(e.data["pr"], 1);
    }

    use super::*;
    use neil_core::{Light, config::Config};
    use neil_runner::{MockExec, Output, Redactor, Rendered, Runner, RunnerPolicy};
    use neil_storage::SessionStatus;
    use std::sync::atomic::{AtomicI64, Ordering};

    const VIEW: &str = r#"{"autoMergeRequest":null,"comments":[],"headRefOid":"abc","isDraft":false,"mergeable":"MERGEABLE","number":42,"reviewDecision":null,"reviewRequests":[],"state":"OPEN","url":"https://github.com/acme/api/pull/42"}"#;

    fn session(db: &Db, location: &str, work_dir: Option<&Path>) -> SessionId {
        let id = SessionId::new();
        db.insert_session(&SessionRow {
            id: id.clone(),
            parent_id: None,
            env_id: "default".into(),
            repo: Some("acme/api".into()),
            title: "t".into(),
            status: SessionStatus::Running,
            state: "unknown".into(),
            light: Light::Unknown,
            pid: None,
            cloud_session_id: None,
            prompt_sha: "x".into(),
            created_at: 1,
            updated_at: 1,
            archived_at: None,
            profile: "default".into(),
            location: location.into(),
            work_dir: work_dir.map(|p| p.display().to_string()),
            agent: "claude".into(),
        })
        .unwrap();
        id
    }

    fn source<E: Exec + 'static>(exec: E, db: &Db, clock: Arc<AtomicI64>) -> GithubPrSource<E> {
        let runner = Arc::new(Runner::new(
            exec,
            RunnerPolicy::read_only(),
            Redactor::default(),
        ));
        let rules = Arc::new(Rules::compile(&Config::default()).unwrap());
        GithubPrSource::new(
            "gh".into(),
            GhClient::new(runner),
            db.clone(),
            Arc::new(move || rules.clone()),
            Arc::new(move || clock.load(Ordering::SeqCst)),
        )
    }

    fn kinds(evs: &[NewEvent]) -> Vec<&str> {
        evs.iter().map(|e| e.kind.as_str()).collect()
    }

    fn track(db: &Db, id: &SessionId, number: u64) {
        db.upsert_pr(&PrTrackerRow {
            session_id: id.clone(),
            repo: "acme/api".into(),
            number,
            stage: "open".into(),
            problems: serde_json::json!([]),
            snapshot: serde_json::json!({}),
            updated_at: 0,
        })
        .unwrap();
    }

    fn exit(stderr: &str) -> Result<Output, RunnerError> {
        Ok(Output {
            code: 1,
            stdout: String::new(),
            stderr: stderr.into(),
        })
    }

    #[tokio::test]
    async fn pr_linked_in_session_events_is_tracked_and_seen() {
        let db = Db::open_in_memory().unwrap();
        let id = session(&db, "cloud", None);
        let other = session(&db, "cloud", None);
        db.append_event(
            &NewEvent {
                session_id: id.clone(),
                kind: "vt.decision".into(),
                data: serde_json::json!({"question":
                    "Created https://github.com/acme/api/pull/42 (see https://github.com/x/y/pull/1)"}),
            },
            5,
        )
        .unwrap();
        let m = MockExec::new();
        m.ok("gh_pr_view", VIEW).ok("gh_pr_checks", "[]");
        let src = source(m, &db, Arc::new(AtomicI64::new(10)));
        let evs = src.poll().await.unwrap();
        // a cloud session's PR is its result: announced, then tracked
        assert_eq!(kinds(&evs), ["session.cloud_pr", "pr.seen"]);
        assert_eq!(evs[1].session_id, id);
        let rows = db.prs_for(&id).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].repo.as_str(), rows[0].number), ("acme/api", 42));
        assert_eq!(rows[0].stage, "open");
        // Other-repo link ignored; another session never gets it; no repeat `pr.seen`.
        assert!(db.prs_for(&other).unwrap().is_empty());
        assert!(src.poll().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn pr_link_read_off_a_cloud_screen_is_tracked() {
        // what the orchestrator records when a cloud session prints its PR link
        let db = Db::open_in_memory().unwrap();
        let id = session(&db, "cloud", None);
        db.append_event(
            &NewEvent {
                session_id: id.clone(),
                kind: "session.pr_url".into(),
                data: serde_json::json!({"url": "https://github.com/acme/api/pull/42"}),
            },
            5,
        )
        .unwrap();
        let m = MockExec::new();
        m.ok("gh_pr_view", VIEW).ok("gh_pr_checks", "[]");
        let src = source(m, &db, Arc::new(AtomicI64::new(10)));
        assert_eq!(
            kinds(&src.poll().await.unwrap()),
            ["session.cloud_pr", "pr.seen"]
        );
        let rows = db.prs_for(&id).unwrap();
        assert_eq!((rows[0].repo.as_str(), rows[0].number), ("acme/api", 42));
    }

    #[tokio::test]
    async fn local_checkout_branch_finds_pr_with_back_off() {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir(t.path().join(".git")).unwrap();
        std::fs::write(t.path().join(".git/HEAD"), "ref: refs/heads/feat-x\n").unwrap();
        let db = Db::open_in_memory().unwrap();
        let id = session(&db, "local", Some(t.path()));
        let m = Arc::new(MockExec::new());
        m.ok("gh_pr_list", "[]")
            .ok("gh_pr_list", r#"[{"number":42,"url":"u","state":"OPEN"}]"#)
            .ok("gh_pr_view", VIEW)
            .ok("gh_pr_checks", "[]");
        let clock = Arc::new(AtomicI64::new(1000));
        let src = source(ArcExec(m.clone()), &db, clock.clone());
        assert!(src.poll().await.unwrap().is_empty());
        assert_eq!(m.count("gh_pr_list"), 1);
        let argv = m.calls()[0].argv().join(" ");
        assert!(argv.contains("--head feat-x"), "{argv}");
        clock.store(1030, Ordering::SeqCst);
        assert!(src.poll().await.unwrap().is_empty());
        assert_eq!(m.count("gh_pr_list"), 1, "backed off");
        clock.store(1061, Ordering::SeqCst);
        assert_eq!(kinds(&src.poll().await.unwrap()), ["pr.seen"]);
        assert_eq!(m.count("gh_pr_list"), 2);
        assert_eq!(db.prs_for(&id).unwrap()[0].number, 42);
        clock.store(5000, Ordering::SeqCst);
        src.poll().await.unwrap();
        assert_eq!(m.count("gh_pr_list"), 2, "no lookups once tracked");
    }

    #[tokio::test]
    async fn cloud_session_pr_is_found_by_its_claude_ai_id_and_announced() {
        let db = Db::open_in_memory().unwrap();
        let id = session(&db, "cloud", None);
        db.set_cloud_session_id(&id, "session_013rdtRmtj82hdAobEo7kNqu")
            .unwrap();
        let m = Arc::new(MockExec::new());
        m.ok("gh_pr_search", "[]")
            .ok(
                "gh_pr_search",
                r#"[{"number":42,"url":"https://github.com/acme/api/pull/42","state":"OPEN"}]"#,
            )
            .ok("gh_pr_view", VIEW)
            .ok("gh_pr_checks", "[]");
        let clock = Arc::new(AtomicI64::new(1000));
        let src = source(ArcExec(m.clone()), &db, clock.clone());
        assert!(src.poll().await.unwrap().is_empty());
        let argv = m.calls()[0].argv().join(" ");
        assert!(
            argv.contains("--state all --search session_013rdtRmtj82hdAobEo7kNqu"),
            "{argv}"
        );
        clock.store(1030, Ordering::SeqCst);
        src.poll().await.unwrap();
        assert_eq!(m.count("gh_pr_search"), 1, "backed off");
        clock.store(1061, Ordering::SeqCst);
        let evs = src.poll().await.unwrap();
        assert_eq!(kinds(&evs), ["session.cloud_pr", "pr.seen"]);
        assert_eq!(evs[0].data["url"], "https://github.com/acme/api/pull/42");
        assert_eq!(db.prs_for(&id).unwrap()[0].number, 42);
        clock.store(5000, Ordering::SeqCst);
        src.poll().await.unwrap();
        assert_eq!(m.count("gh_pr_search"), 2, "no lookups once tracked");
    }

    #[tokio::test]
    async fn main_branch_and_cloud_sessions_are_not_looked_up() {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir(t.path().join(".git")).unwrap();
        std::fs::write(t.path().join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        let db = Db::open_in_memory().unwrap();
        session(&db, "local", Some(t.path()));
        session(&db, "cloud", None);
        let m = Arc::new(MockExec::new());
        m.ok("gh_pr_list", r#"[{"number":1}]"#);
        let src = source(ArcExec(m.clone()), &db, Arc::new(AtomicI64::new(1)));
        assert!(src.poll().await.unwrap().is_empty());
        assert_eq!(m.calls().len(), 0);
    }

    #[tokio::test]
    async fn poll_failure_is_reported_when_it_changes_and_on_recovery() {
        let db = Db::open_in_memory().unwrap();
        let id = session(&db, "cloud", None);
        track(&db, &id, 42);
        let m = MockExec::new();
        m.script("gh_pr_view", exit("HTTP 502"))
            .script("gh_pr_view", exit("HTTP 502"))
            .script("gh_pr_view", exit("HTTP 503"))
            .ok("gh_pr_view", VIEW)
            .ok("gh_pr_checks", "[]");
        let src = source(m, &db, Arc::new(AtomicI64::new(1)));
        assert_eq!(kinds(&src.poll().await.unwrap()), ["pr.poll_failed"]);
        assert!(src.poll().await.unwrap().is_empty(), "same error: quiet");
        assert_eq!(kinds(&src.poll().await.unwrap()), ["pr.poll_failed"]);
        assert_eq!(
            kinds(&src.poll().await.unwrap()),
            ["pr.poll_recovered", "pr.seen"]
        );
        assert!(src.poll().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn gh_missing_is_reported_once_not_per_pr() {
        let db = Db::open_in_memory().unwrap();
        let id = session(&db, "cloud", None);
        track(&db, &id, 1);
        track(&db, &id, 2);
        let m = MockExec::new();
        m.script(
            "gh_pr_view",
            Err(RunnerError::Io(
                "No such file or directory (os error 2)".into(),
            )),
        );
        let src = source(m, &db, Arc::new(AtomicI64::new(1)));
        let evs = src.poll().await.unwrap();
        assert_eq!(kinds(&evs), ["pr.gh_unavailable"]);
        assert!(evs[0].data["error"].as_str().unwrap().contains("not found"));
        assert!(src.poll().await.unwrap().is_empty());
    }

    /// `gh` hangs for PR 1 only.
    struct HangOne(MockExec);
    #[async_trait]
    impl Exec for HangOne {
        async fn run(&self, r: &Rendered, t: Duration) -> Result<Output, RunnerError> {
            if r.shape() == "gh_pr_view" && r.argv().iter().any(|a| a == "1") {
                std::future::pending::<()>().await;
            }
            self.0.run(r, t).await
        }
    }
    struct ArcExec(Arc<MockExec>);
    #[async_trait]
    impl Exec for ArcExec {
        async fn run(&self, r: &Rendered, t: Duration) -> Result<Output, RunnerError> {
            self.0.run(r, t).await
        }
    }

    #[tokio::test]
    async fn one_hung_gh_does_not_stall_other_prs() {
        let db = Db::open_in_memory().unwrap();
        let id = session(&db, "cloud", None);
        track(&db, &id, 1);
        track(&db, &id, 42);
        let m = MockExec::new();
        m.ok("gh_pr_view", VIEW).ok("gh_pr_checks", "[]");
        let mut src = source(HangOne(m), &db, Arc::new(AtomicI64::new(1)));
        src.call_timeout = Duration::from_millis(200);
        let t0 = std::time::Instant::now();
        let evs = src.poll().await.unwrap();
        assert!(t0.elapsed() < Duration::from_secs(5));
        let mut k = kinds(&evs);
        k.sort_unstable();
        assert_eq!(k, ["pr.poll_failed", "pr.seen"]);
        let failed = evs.iter().find(|e| e.kind == "pr.poll_failed").unwrap();
        assert_eq!(failed.data["pr"], 1);
        assert_eq!(failed.data["error"], "timeout");
    }
    const CSID: &str = "session_01AbCdEfGhIj";

    fn status_json(state: &str, subs: &str, kids: &str) -> String {
        format!(r#"{{"children":[{kids}],"state":"{state}","subagents":[{subs}],"v":1}}"#)
    }

    fn listing(sha: &str) -> String {
        format!("{sha}\trefs/heads/claude/neil-status/01AbCdEfGhIj\n")
    }

    fn cloud_session(db: &Db, dir: &Path, state: &str) -> SessionId {
        let id = session(db, "cloud", Some(dir));
        db.set_cloud_session_id(&id, CSID).unwrap();
        db.set_rule_state(&id, state, Light::Green).unwrap();
        id
    }

    fn shapes(m: &MockExec) -> Vec<&'static str> {
        m.calls().iter().map(|c| c.shape()).collect()
    }

    #[tokio::test]
    async fn cloud_status_branch_becomes_an_event_once_per_commit() {
        let t = tempfile::tempdir().unwrap();
        let db = Db::open_in_memory().unwrap();
        let id = cloud_session(&db, t.path(), "in_cloud");
        let (a, b) = ("a".repeat(40), "b".repeat(40));
        let sub = r#"{"id":"a1","state":"running","type":"Explore"}"#;
        let m = Arc::new(MockExec::new());
        m.ok("gh_pr_search", "[]")
            .ok("git_ls_remote_status", &listing(&a))
            .ok("git_fetch_status", "")
            .ok("git_cat_status", &status_json("busy", sub, r#""01Kid""#))
            .ok("git_ls_remote_status", &listing(&a))
            .ok("git_ls_remote_status", &listing(&b))
            .ok("git_fetch_status", "")
            .ok("git_cat_status", &status_json("idle", "", ""));
        let src = source(ArcExec(m.clone()), &db, Arc::new(AtomicI64::new(1)));
        let evs = src.poll().await.unwrap();
        assert_eq!(kinds(&evs), ["session.cloud_status"]);
        assert_eq!(evs[0].session_id, id);
        assert_eq!(evs[0].data["state"], "busy");
        assert_eq!(evs[0].data["subagents"][0]["type"], "Explore");
        assert_eq!(evs[0].data["children"][0], "01Kid");
        let calls = m.calls();
        let argv = |n: &str| {
            calls
                .iter()
                .find(|c| c.shape() == n)
                .unwrap()
                .argv()
                .join(" ")
        };
        assert!(
            argv("git_ls_remote_status")
                .ends_with("ls-remote --refs origin refs/heads/claude/neil-status/*")
        );
        assert!(
            argv("git_fetch_status").ends_with("origin refs/heads/claude/neil-status/01AbCdEfGhIj")
        );
        assert!(argv("git_cat_status").ends_with(&format!("cat-file blob {a}:status.json")));
        // same commit: only the listing, nothing fetched, no event
        assert!(src.poll().await.unwrap().is_empty());
        assert_eq!(
            shapes(&m)
                .iter()
                .filter(|s| **s == "git_fetch_status")
                .count(),
            1
        );
        let evs = src.poll().await.unwrap();
        assert_eq!(evs[0].data["state"], "idle");
        assert!(evs[0].data["subagents"].as_array().unwrap().is_empty());
        assert!(
            !shapes(&m).contains(&"git_delete_status"),
            "idle keeps the branch"
        );
    }

    #[tokio::test]
    async fn done_status_is_reported_then_the_branch_is_deleted_once() {
        let t = tempfile::tempdir().unwrap();
        let db = Db::open_in_memory().unwrap();
        cloud_session(&db, t.path(), "cloud_idle");
        let a = "a".repeat(40);
        let m = Arc::new(MockExec::new());
        m.ok("gh_pr_search", "[]")
            .ok("git_ls_remote_status", &listing(&a))
            .ok("git_fetch_status", "")
            .ok("git_cat_status", &status_json("done", "", ""))
            .ok("git_delete_status", "");
        let src = source(ArcExec(m.clone()), &db, Arc::new(AtomicI64::new(1)));
        let evs = src.poll().await.unwrap();
        assert_eq!(evs[0].data["state"], "done");
        let del = m
            .calls()
            .into_iter()
            .find(|c| c.shape() == "git_delete_status")
            .unwrap();
        assert!(
            del.argv()
                .join(" ")
                .ends_with("push origin --delete refs/heads/claude/neil-status/01AbCdEfGhIj")
        );
        // a failed delete is not retried in a loop
        assert!(src.poll().await.unwrap().is_empty());
        assert_eq!(
            shapes(&m)
                .iter()
                .filter(|s| **s == "git_delete_status")
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn garbage_status_and_unlisted_sessions_make_no_event() {
        let t = tempfile::tempdir().unwrap();
        let db = Db::open_in_memory().unwrap();
        cloud_session(&db, t.path(), "in_cloud");
        let a = "a".repeat(40);
        let m = Arc::new(MockExec::new());
        m.ok("gh_pr_search", "[]")
            .ok("git_ls_remote_status", "")
            .ok("git_ls_remote_status", &listing(&a))
            .ok("git_fetch_status", "")
            .ok("git_cat_status", r#"{"state":"idle","v":9}"#);
        let src = source(ArcExec(m.clone()), &db, Arc::new(AtomicI64::new(1)));
        assert!(src.poll().await.unwrap().is_empty());
        assert!(src.poll().await.unwrap().is_empty());
        assert!(!shapes(&m).contains(&"git_delete_status"));
    }

    #[tokio::test]
    async fn status_events_pass_the_redaction() {
        let e = redacted(NewEvent {
            session_id: SessionId::new(),
            kind: "session.cloud_status".into(),
            data: serde_json::json!({"state": "busy", "children": ["ghp_abcdefghijklmnop0123"]}),
        });
        assert!(!e.data.to_string().contains("ghp_abcdefghijklmnop0123"));
    }
    #[tokio::test]
    async fn archived_session_only_deletes_its_status_branch() {
        let t = tempfile::tempdir().unwrap();
        let db = Db::open_in_memory().unwrap();
        let id = cloud_session(&db, t.path(), "cloud_busy");
        db.archive(&id, 5).unwrap();
        let m = Arc::new(MockExec::new());
        m.ok("gh_pr_search", "[]")
            .ok("git_ls_remote_status", &listing(&"a".repeat(40)))
            .ok("git_delete_status", "");
        let src = source(ArcExec(m.clone()), &db, Arc::new(AtomicI64::new(1)));
        assert!(src.poll().await.unwrap().is_empty());
        assert_eq!(
            shapes(&m)
                .into_iter()
                .filter(|s| s.starts_with("git_"))
                .collect::<Vec<_>>(),
            ["git_ls_remote_status", "git_delete_status"]
        );
    }
}
