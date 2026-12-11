//! Event sources. `github_pr` is real; the generic engine is a v0.4 stub.
use crate::wire::Wire;
use async_trait::async_trait;
use neil_core::{NewEvent, PrRef, RepoSlug, SessionId};
use neil_github::{GhClient, GhError, PrSnapshot, first_failure, pr_refs_in, to_tracker_event};
use neil_rules::Rules;
use neil_runner::{BranchName, CloudSessionRef, Exec, Runner, RunnerError, RunnerPolicy};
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
    /// A source that can be asked to poll now: its task ends the wait between two polls
    /// when this is notified ([`wait`]). `None`: the source polls on its schedule only.
    fn on_demand(&self) -> Option<&'static tokio::sync::Notify> {
        None
    }
}

/// The wait between two polls of a source's task: `every`, or less when the source is
/// asked to poll now. Returns false when the task has to stop.
async fn wait(
    poke: Option<&tokio::sync::Notify>,
    every: Duration,
    stop: &CancellationToken,
) -> bool {
    let asked = async {
        match poke {
            Some(n) => n.notified().await,
            None => std::future::pending().await,
        }
    };
    tokio::select! {
        () = stop.cancelled() => false,
        () = tokio::time::sleep(every) => true,
        () = asked => true,
    }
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
    /// Sessions the config hides are not looked up and their PRs not polled.
    pub scope: neil_core::scope_filter::ScopeFn,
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
            scope: neil_core::scope_filter::ScopeFilter::noop_fn(),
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

/// The branch of a cloud session as the cloud API named it (event `session.discovered`, no
/// other read); `None` for `main` / `master` or a name `gh` would refuse.
fn discovered_branch(db: &Db, id: &SessionId) -> Option<BranchName> {
    let e = db.latest_event(id, "session.discovered").ok()??;
    let b = e.data.get("branch")?.as_str()?;
    if matches!(b, "main" | "master") {
        return None;
    }
    BranchName::new(b).ok()
}

impl<E: Exec + 'static> GithubPrSource<E> {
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
        // Enterprise PLAN C3: the branch the cloud API named (`session.discovered`) is asked
        // first (`gh pr list --head`), then the search by id. One back-off for both.
        let head = discovered_branch(&self.db, &s.id);
        let gh = &self.gh;
        let find = async move {
            if let Some(h) = &head
                && let Ok(Some(n)) = gh.find_pr(repo, h).await
            {
                return Ok(Some(n));
            }
            gh.find_session_pr(repo, &csid).await
        };
        self.rate_limited(s, key, find, repo).await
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
        let scope = (self.scope)();
        let mut sessions = self
            .db
            .list_sessions(SessionFilter::default())
            .map_err(|e| fail(&e))?;
        sessions.retain(|s| scope.visible_at(&s.profile, &s.location, s.repo.as_deref()));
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
            jobs.spawn(neil_core::task::boxed(async move {
                let _permit = sem.acquire_owned().await;
                let gh = GhClient::new(runner);
                let r = tokio::time::timeout(limit, gh.snapshot(&pr))
                    .await
                    .unwrap_or(Err(GhError::Runner(RunnerError::Timeout)));
                (i, r)
            }));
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
            for (kind, mut data) in to_tracker_event(prev.as_ref(), &cur) {
                if kind == "pr.checks_failed" {
                    // One call per transition (the event fires once), never per poll.
                    let f = match row.repo.parse() {
                        Ok(repo) => tokio::time::timeout(
                            self.call_timeout,
                            first_failure(&runner, &repo, row.number),
                        )
                        .await
                        .ok()
                        .flatten(),
                        Err(_) => None,
                    };
                    enrich_failed(&mut data, f);
                }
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

/// Adds the first failed check and its error lines to a `pr.checks_failed` event.
fn enrich_failed(data: &mut serde_json::Value, f: Option<(String, Vec<String>)>) {
    if let (Some((name, lines)), Some(m)) = (f, data.as_object_mut()) {
        m.insert("check".into(), name.into());
        m.insert("lines".into(), lines.into());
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
/// `github_pr`, `cloud_discovery` and `cloud_api` are active; other kinds log once and stop.
/// Run blocking database work without holding an async worker (plan 5.7): on a multi-thread
/// runtime the worker hands its other tasks over first; anywhere else it just runs.
pub fn off_worker<R>(f: impl FnOnce() -> R) -> R {
    use tokio::runtime::{Handle, RuntimeFlavor};
    match Handle::try_current() {
        Ok(h) if h.runtime_flavor() == RuntimeFlavor::MultiThread => tokio::task::block_in_place(f),
        _ => f(),
    }
}

/// A source that answered `NotSupported` is not polled again until the config in effect is
/// another one (improve 8.3: it used to stop for good).
#[derive(Default)]
struct Parked(Option<Arc<neil_core::config::Config>>);

impl Parked {
    fn park(&mut self, cfg: Arc<neil_core::config::Config>) {
        self.0 = Some(cfg);
    }
    /// Whether to poll now; un-parks when `cfg` is not the config it was parked under.
    fn poll_now(&mut self, cfg: &Arc<neil_core::config::Config>) -> bool {
        if self.0.as_ref().is_some_and(|seen| Arc::ptr_eq(seen, cfg)) {
            return false;
        }
        self.0 = None;
        true
    }
}

pub fn spawn_all(w: &Arc<Wire>, stop: CancellationToken) {
    let mut all: Vec<(Box<dyn Source>, u64)> = vec![];
    let api_served = crate::cloud_api_source::ApiServed::default();
    let implicit = implicit_cloud_api(&w.cfg);
    for s in w.cfg.source.iter().chain(implicit.as_ref()) {
        if !s.enabled {
            continue;
        }
        if s.kind == "cloud_api" {
            for mut src in cloud_api_sources(w, s, &api_served) {
                src.quiet = implicit.as_ref().is_some_and(|i| std::ptr::eq(i, s));
                all.push((Box::new(src), s.every_secs));
            }
            continue;
        }
        let src: Box<dyn Source> = if s.kind == "github_pr" {
            let mut src = GithubPrSource::new(
                s.id.clone(),
                GhClient::new(w.runner.clone()),
                w.db.clone(),
                {
                    let o = w.orchestrator.clone();
                    Arc::new(move || o.rules())
                },
                Arc::new(|| time::OffsetDateTime::now_utc().unix_timestamp()),
            );
            let o = w.orchestrator.clone();
            src.scope = Arc::new(move || o.scope());
            Box::new(src)
        } else if s.kind == "cloud_discovery" {
            let mut repos = s.repos.clone();
            repos.extend(w.cfg.repos.iter().map(|r| r.slug.to_string()));
            // a profile with its own `gh` login is scanned with that login, by its own source
            let own: Vec<_> = w
                .cfg
                .profiles
                .iter()
                .filter(|(_, p)| p.gh_config_dir.is_some())
                .collect();
            repos.extend(
                w.cfg
                    .profiles
                    .values()
                    .filter(|p| p.gh_config_dir.is_none())
                    .flat_map(|p| {
                        (p.repos.iter().flatten())
                            .filter(|r| neil_core::cloud_discovery::is_exact_repo(r))
                            .map(ToString::to_string)
                    }),
            );
            let default_profile = neil_core::config::active_profile_name(&w.cfg, None, None)
                .unwrap_or_else(|_| "default".into());
            for (name, p) in own {
                let Some(dir) = p.gh_config_dir.as_deref() else {
                    continue;
                };
                let runner = gh_login_runner(dir);
                let prepos = (p.repos.iter().flatten())
                    .filter(|r| neil_core::cloud_discovery::is_exact_repo(r))
                    .map(ToString::to_string)
                    .collect();
                let scopes = p
                    .cloud_scope
                    .iter()
                    .map(|sc| (name.clone(), sc.clone()))
                    .collect();
                let mut src = cloud_source(
                    format!("{}:{name}", s.id),
                    runner,
                    w,
                    s,
                    Scope {
                        repos: prepos,
                        profile: name.clone(),
                        scopes,
                        serves: vec![],
                    },
                );
                src.api_served = api_served.clone();
                all.push((Box::new(src), s.every_secs));
            }
            // the default login serves every profile without its own `gh` login
            let shared = || {
                w.cfg
                    .profiles
                    .iter()
                    .filter(|(_, p)| p.gh_config_dir.is_none())
            };
            let scopes = shared()
                .filter_map(|(n, p)| Some((n.clone(), p.cloud_scope.clone()?)))
                .collect();
            let serves = shared().map(|(n, _)| n.clone()).collect();
            let mut src = cloud_source(
                s.id.clone(),
                w.runner.clone(),
                w,
                s,
                Scope {
                    repos,
                    profile: default_profile,
                    scopes,
                    serves,
                },
            );
            src.api_served = api_served.clone();
            Box::new(src)
        } else {
            Box::new(GenericSource(s.id.clone()))
        };
        all.push((src, s.every_secs));
    }
    for (src, every_secs) in all {
        let (w, stop, every) = (
            w.clone(),
            stop.clone(),
            Duration::from_secs(every_secs.max(1)),
        );
        tokio::spawn(neil_core::task::boxed(async move {
            let mut parked = Parked::default();
            loop {
                // An unsupported source is asked again only after a config reload.
                if !parked.poll_now(&w.orchestrator.cfg()) {
                    if !wait(None, every, &stop).await {
                        return;
                    }
                    continue;
                }
                let res = src.poll().await;
                let at = time::OffsetDateTime::now_utc().unix_timestamp();
                // The footer's source ages (round 3 WP8): last good read, or why it failed.
                match &res {
                    Ok(_) => neil_core::sync_status::ok(src.id(), at),
                    Err(SourceError::NotSupported(_)) => {}
                    Err(e) => neil_core::sync_status::failed(
                        src.id(),
                        at,
                        &neil_runner::Redactor::default().redact(&e.to_string()),
                    ),
                }
                match res {
                    Ok(evs) => {
                        let now = at;
                        for e in evs {
                            let e = redacted(e);
                            if let Ok(ev) = w.db.track(w.db.append_event(&e, now)) {
                                w.bus.publish(ev);
                            }
                        }
                    }
                    Err(SourceError::NotSupported(m)) => {
                        tracing::warn!(
                            "source {}: {m}; checked again when the config changes",
                            src.id()
                        );
                        parked.park(w.orchestrator.cfg());
                    }
                    Err(e) => tracing::warn!("source {}: {e}", src.id()),
                }
                if !wait(src.on_demand(), every, &stop).await {
                    return;
                }
            }
        }));
    }
}

/// How long the helper waits for one answer of the CLI.
const CLOUD_API_TIMEOUT: Duration = Duration::from_secs(40);

/// One claude login of the config: the profiles that share it and how to ask its CLI.
pub struct ApiLogin {
    /// The first profile of the login (the default profile first): adopted rows get it unless
    /// a `cloud_scope` routes them to another profile of the login.
    pub profile: String,
    /// The other profiles of the login.
    pub serves: Vec<String>,
    /// `cloud_scope` of the login's profiles.
    pub scopes: Vec<(String, Vec<String>)>,
    pub spec: neil_backend::CloudHostSpec,
}

impl ApiLogin {
    /// Asks the CLI for the session list. Blocking.
    pub fn list(
        &self,
        now: i64,
        adopt_max_age_secs: i64,
    ) -> Result<neil_backend::CloudList, neil_backend::CloudHostError> {
        std::fs::create_dir_all(&self.spec.cwd)
            .map_err(|e| neil_backend::CloudHostError::Spawn(e.kind().to_string()))?;
        neil_backend::list_cloud_sessions(&self.spec, now, adopt_max_age_secs)
    }
}

/// The claude logins of `cfg`: profiles that share a login (same `claude_config_dir`, `home`
/// and binary) are one entry, under the first of them (the default profile first).
pub fn cloud_api_logins(cfg: &neil_core::config::Config) -> Vec<ApiLogin> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let default_profile = neil_core::config::active_profile_name(cfg, None, None)
        .unwrap_or_else(|_| "default".into());
    let mut names: Vec<&String> = cfg.profiles.keys().collect();
    neil_core::sort::by_key(&mut names, |n| (**n != default_profile, (*n).clone()));
    let scratch = crate::wire::data_dir(cfg).join("cloud-host");
    let mut out: Vec<ApiLogin> = vec![];
    for name in names {
        let p = &cfg.profiles[name];
        let program = p.claude_bin(cfg).to_string();
        let profile_env = p.launch_env(home.as_deref());
        let scope = p.cloud_scope.clone().map(|sc| (name.clone(), sc));
        if let Some(l) = out
            .iter_mut()
            .find(|l| l.spec.program == program && l.spec.profile_env == profile_env)
        {
            l.serves.push(name.clone());
            l.scopes.extend(scope);
            continue;
        }
        out.push(ApiLogin {
            profile: name.clone(),
            serves: vec![],
            scopes: scope.into_iter().collect(),
            spec: neil_backend::CloudHostSpec {
                program,
                profile_env,
                cwd: scratch.clone(),
                timeout: CLOUD_API_TIMEOUT,
            },
        });
    }
    out
}

/// The `cloud_api` source Neil runs when the config has none (not even a disabled one): the
/// local `claude` login is asked every 60 s; when it is not signed in with a claude.ai account
/// the source stays quiet and asks again every few minutes (one cached, off-thread check).
pub fn implicit_cloud_api(
    cfg: &neil_core::config::Config,
) -> Option<neil_core::config::schema::Source> {
    if cfg.source.iter().any(|s| s.kind == "cloud_api") {
        return None;
    }
    serde_json::from_value(serde_json::json!({"id": "cloud_api", "kind": "cloud_api"})).ok()
}

/// One `cloud_api` source per claude login of the config.
fn cloud_api_sources(
    w: &Arc<Wire>,
    s: &neil_core::config::schema::Source,
    served: &crate::cloud_api_source::ApiServed,
) -> Vec<crate::cloud_api_source::CloudApiSource> {
    cloud_api_logins(&w.cfg)
        .into_iter()
        .map(|login| {
            let login = Arc::new(login);
            let l = login.clone();
            let mut src = crate::cloud_api_source::CloudApiSource::new(
                format!("{}:{}", s.id, login.profile),
                login.profile.clone(),
                w.db.clone(),
                Arc::new(|| time::OffsetDateTime::now_utc().unix_timestamp()),
                Arc::new(move |now, age| l.list(now, age)),
                served.clone(),
            );
            src.serves = login.serves.clone();
            src.scopes = login.scopes.clone();
            src.adopt_max_age_secs =
                i64::try_from(s.adopt_max_age_days.saturating_mul(86_400)).unwrap_or(i64::MAX);
            src
        })
        .collect()
}

/// Read-only runner whose `gh` calls use the login in `gh_config_dir` (absolute or `~/…`).
pub fn gh_login_runner(gh_config_dir: &str) -> Arc<Runner<neil_runner::ProcessExec>> {
    let dir = neil_core::config::expand_home(gh_config_dir, None);
    let exec = neil_runner::ProcessExec::from_env(
        std::env::vars().chain([("GH_CONFIG_DIR".into(), dir.display().to_string())]),
    );
    Arc::new(Runner::new(
        exec,
        RunnerPolicy::read_only(),
        neil_runner::Redactor::default(),
    ))
}

/// What one `cloud_discovery` source covers: its repositories, default profile and scopes.
struct Scope {
    repos: Vec<String>,
    profile: String,
    scopes: Vec<(String, Vec<String>)>,
    serves: Vec<String>,
}

/// One `cloud_discovery` source for the `gh` login behind `runner`.
fn cloud_source<E: neil_runner::Exec + 'static>(
    id: String,
    runner: Arc<Runner<E>>,
    w: &Arc<Wire>,
    s: &neil_core::config::schema::Source,
    sc: Scope,
) -> crate::cloud_source::CloudDiscoverySource<E> {
    let mut seen = HashSet::new();
    let repos = sc
        .repos
        .into_iter()
        .filter(|r| seen.insert(r.to_ascii_lowercase()))
        .collect();
    let mut src = crate::cloud_source::CloudDiscoverySource::new(
        id,
        runner,
        w.db.clone(),
        Arc::new(|| time::OffsetDateTime::now_utc().unix_timestamp()),
    );
    src.repos = repos;
    src.scan_account = s.scan_account;
    src.status_ref = s.status_ref;
    src.adopt_max_age_secs =
        i64::try_from(s.adopt_max_age_days.saturating_mul(86_400)).unwrap_or(i64::MAX);
    src.profile = sc.profile;
    src.scopes = sc.scopes;
    src.serves = sc.serves;
    let o = w.orchestrator.clone();
    src.scope = Arc::new(move || o.scope());
    src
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
    /// stage-spec §11, I20: a source that can be asked polls again at once when asked; one
    /// that cannot keeps its schedule; a stop ends both.
    #[tokio::test]
    async fn the_wait_between_polls_ends_when_the_source_is_asked() {
        let (poke, stop) = (
            Arc::new(tokio::sync::Notify::new()),
            CancellationToken::new(),
        );
        let (hour, short) = (Duration::from_secs(3600), Duration::from_millis(100));
        let (p, s) = (poke.clone(), stop.clone());
        let asked = tokio::spawn(async move { wait(Some(&p), hour, &s).await });
        let s = stop.clone();
        let plain = tokio::spawn(async move { wait(None, hour, &s).await });
        tokio::time::sleep(short).await;
        assert!(!asked.is_finished() && !plain.is_finished());
        // As `cloud_api_source::check_now` does it: no permit is kept, nothing blocks.
        poke.notify_waiters();
        let woke = tokio::time::timeout(Duration::from_secs(10), asked).await;
        assert!(woke.expect("it waited on").unwrap());
        assert!(!plain.is_finished(), "a source that was not asked polled");
        // Asked while nothing waits: the next wait is a whole one.
        poke.notify_waiters();
        let (p, s) = (poke.clone(), stop.clone());
        let later = tokio::spawn(async move { wait(Some(&p), hour, &s).await });
        tokio::time::sleep(short).await;
        assert!(!later.is_finished());
        // The schedule still ends a wait, and a stop ends every wait.
        assert!(wait(Some(&poke), Duration::from_millis(1), &stop).await);
        stop.cancel();
        assert!(!later.await.unwrap() && !plain.await.unwrap());
    }

    #[test]
    fn enrich_failed_merges_only_when_some() {
        let mut d = serde_json::json!({ "pr": 1 });
        enrich_failed(&mut d, None);
        assert_eq!(d, serde_json::json!({ "pr": 1 }));
        enrich_failed(&mut d, Some(("build".into(), vec!["FAIL x".into()])));
        assert_eq!(d["check"], "build");
        assert_eq!(d["lines"][0], "FAIL x");
        assert_eq!(d["pr"], 1);
    }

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

    /// C3: a cloud session's branch from `session.discovered` is asked first; the search by
    /// its claude.ai id only when no PR has that head.
    #[tokio::test]
    async fn branch_lookup_before_search_fallback() {
        let db = Db::open_in_memory().unwrap();
        let id = session(&db, "cloud", None);
        db.set_cloud_session_id(&id, "session_013rdtRmtj82hdAobEo7kNqu")
            .unwrap();
        db.append_event(
            &NewEvent {
                session_id: id.clone(),
                kind: "session.discovered".into(),
                data: serde_json::json!({"repo": "acme/api", "branch": "claude/fix-login"}),
            },
            1,
        )
        .unwrap();
        let m = Arc::new(MockExec::new());
        m.ok("gh_pr_list", "[]")
            .ok("gh_pr_search", "[]")
            .ok("gh_pr_list", r#"[{"number":77}]"#)
            .ok("gh_pr_view", VIEW)
            .ok("gh_pr_checks", "[]");
        let clock = Arc::new(AtomicI64::new(1000));
        let src = source(ArcExec(m.clone()), &db, clock.clone());
        assert!(src.poll().await.unwrap().is_empty());
        let calls: Vec<String> = m.calls().iter().map(|c| c.argv().join(" ")).collect();
        assert!(calls[0].contains("--head claude/fix-login"), "{calls:?}");
        assert!(
            calls[1].contains("--search session_013rdtRmtj82hdAobEo7kNqu"),
            "{calls:?}"
        );
        clock.store(1061, Ordering::SeqCst);
        let evs = src.poll().await.unwrap();
        assert_eq!(kinds(&evs), ["session.cloud_pr", "pr.seen"]);
        assert_eq!(
            m.count("gh_pr_search"),
            1,
            "found by branch: no second search"
        );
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
}

#[cfg(test)]
mod implicit_cloud_api_tests {
    use super::implicit_cloud_api;
    use neil_core::config::Config;

    fn cfg(toml: &str) -> Config {
        toml::from_str(toml).unwrap()
    }

    #[test]
    fn implicit_unless_configured_or_disabled() {
        let i = implicit_cloud_api(&Config::default()).unwrap();
        assert_eq!(
            (i.kind.as_str(), i.every_secs, i.enabled),
            ("cloud_api", 60, true)
        );
        let c = cfg("[[source]]\nid = \"a\"\nkind = \"cloud_api\"\nevery_secs = 30\n");
        assert!(implicit_cloud_api(&c).is_none());
        let c = cfg("[[source]]\nid = \"a\"\nkind = \"cloud_api\"\nenabled = false\n");
        assert!(implicit_cloud_api(&c).is_none());
        assert!(!c.source[0].enabled);
        let c = cfg("[[source]]\nid = \"g\"\nkind = \"github_pr\"\n");
        assert!(implicit_cloud_api(&c).is_some());
    }

    /// Improve 8.3: `NotSupported` parks a source until the config is reloaded.
    #[test]
    fn not_supported_is_rechecked_after_a_config_reload() {
        let cfg = std::sync::Arc::new(neil_core::config::Config::default());
        let mut p = super::Parked::default();
        assert!(p.poll_now(&cfg));
        p.park(cfg.clone());
        assert!(!p.poll_now(&cfg), "same config: not asked again");
        assert!(!p.poll_now(&cfg));
        let reloaded = std::sync::Arc::new(neil_core::config::Config::default());
        assert!(p.poll_now(&reloaded), "a reload asks again");
        assert!(p.poll_now(&reloaded), "and it stays un-parked");
    }
}
