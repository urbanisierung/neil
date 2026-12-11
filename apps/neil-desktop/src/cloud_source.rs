//! `cloud_discovery` source (docs/design/cloud-discovery.md): finds Claude Code cloud sessions
//! Neil did not start, from what they leave on GitHub (`claude/*` branches and the
//! `Claude-Session` commit trailer), read with the user's own `gh` login. Read-only: the one
//! write is the delete of a leftover / finished `claude/neil-status/*` ref. With
//! `status_ref = true` it also reads the optional status ref a hook in the session writes
//! (busy / idle / done, children, subagents); see the "status ref" section of the design doc.
use crate::source::{Source, SourceError};
use async_trait::async_trait;
use neil_core::sort::Gather;
use neil_core::{
    Light, NewEvent, RepoSlug, SessionId,
    cloud_discovery::{self as cd, PushedRef, SessionSummary},
    cloud_hook::{self, CloudStatus},
};
use neil_github::GhError;
use neil_runner::{
    ApiPath, BranchName, ClaudeBranch, CloudSessionRef, Etag, Exec, Login, Runner, SafeDir, Shape,
};
use neil_storage::{Db, SessionFilter, SessionRow, SessionStatus};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

/// Most repositories watched per tick.
const MAX_REPOS: usize = 30;
/// Commits per page of a compare read.
const COMPARE_PAGE: u64 = 50;
/// Most `commits` reads per tick; the rest wait for the next one.
const MAX_COMMIT_READS: usize = 10;
/// A repository found only through the user's event feed (or a row's repository) stays watched
/// this long.
const ACCOUNT_REPO_TTL: i64 = 14 * 24 * 3600;
/// A repository with no change for this long is looked at every `IDLE_EVERY`th tick.
const IDLE_AFTER: i64 = 24 * 3600;
const IDLE_EVERY: u64 = 10;
/// Back-off after a failed read: first wait, doubling up to the cap.
const FIRST_WAIT: i64 = 60;
const MAX_WAIT: i64 = 30 * 60;
/// The longest wait a `Retry-After` / rate-limit reset can ask for.
const RETRY_AFTER_MAX: i64 = 60 * 60;
/// A repository that answered 404 is left alone this long.
const MISSING_WAIT: i64 = 3600;
const TITLE_MAX: usize = 160;
/// Most `status.json` reads per tick.
const MAX_STATUS_READS: usize = 10;
/// A status ref nobody changed for this long is deleted (own sessions only).
const STATUS_MAX_AGE: i64 = 7 * 24 * 3600;
/// `owner/*` scopes are enumerated at most this often per owner.
const OWNER_EVERY: i64 = 600;

pub struct CloudDiscoverySource<E: Exec> {
    pub id: String,
    pub runner: Arc<Runner<E>>,
    pub db: Db,
    pub now: Arc<dyn Fn() -> i64 + Send + Sync>,
    /// Repositories always watched (`source.repos`, `[[repos]]`, profile repos), `owner/name`.
    pub repos: Vec<String>,
    pub scan_account: bool,
    pub adopt_max_age_secs: i64,
    /// Also read (and later delete) the optional status refs `claude/neil-status/<id>`.
    pub status_ref: bool,
    /// Profile an adopted session gets unless a scope routes it elsewhere (the default
    /// profile of this source).
    pub profile: String,
    /// `cloud_scope` of the profiles this login serves: (profile, `owner/*` | `owner/name`).
    pub scopes: Vec<(String, Vec<String>)>,
    /// Profiles whose rows this source follows besides `profile` (same `gh` login).
    pub serves: Vec<String>,
    /// Profiles whose session list comes from the `cloud_api` source right now: no adoption
    /// and no clean-up for them here, and their busy / idle state is not replaced.
    pub api_served: crate::cloud_api_source::ApiServed,
    pub call_timeout: Duration,
    /// Rows the config hides are not followed (their repositories are not read).
    pub scope: neil_core::scope_filter::ScopeFn,
    state: Mutex<St>,
}

#[derive(Default)]
struct St {
    login: Option<String>,
    events_etag: Option<String>,
    /// Repositories found in the event feed: lowercase name -> (name, last seen).
    account: HashMap<String, (String, i64)>,
    /// `claude/*` branches the user pushed themselves: (lowercase repo, branch) -> last seen.
    own: HashMap<(String, String), i64>,
    repos: HashMap<String, RepoSt>,
    /// Next allowed call time and the wait that produced it.
    backoff: Option<(i64, i64)>,
    memo: HashMap<SessionId, Memo>,
    /// Leftover status branches a delete was already attempted for in this run.
    cleaned: HashSet<(String, String)>,
    /// Status refs (lowercase repo, id) read this run.
    statuses: HashMap<(String, String), StatusSt>,
    /// Status refs a delete was already attempted for in this run.
    status_deleted: HashSet<(String, String)>,
    tick: u64,
    /// `owner/*` scopes: lowercase owner -> enumeration state.
    owners: HashMap<String, OwnerSt>,
    /// Last enumeration failure per owner (logged once per change).
    scope_errors: HashMap<String, String>,
    /// Last read failure per repository skipped in a poll (logged once per change).
    repo_errors: HashMap<String, String>,
    /// Seconds GitHub asked to wait (`Retry-After`, or the rate limit's reset) on the last
    /// 403/429; taken by the next [`CloudDiscoverySource::failed`].
    retry_after: Option<i64>,
}

#[derive(Default)]
struct OwnerSt {
    next: i64,
    repos: Vec<String>,
}

struct StatusSt {
    /// Sha of the ref whose `status.json` was read.
    sha: String,
    /// `None`: the file was missing or malformed.
    status: Option<CloudStatus>,
    /// When Neil first saw this sha (the 7-day sweep counts from here).
    changed_at: i64,
    /// What was last emitted: (sha, state).
    emitted: Option<(String, &'static str)>,
}

#[derive(Default)]
struct RepoSt {
    name: String,
    etag: Option<String>,
    /// Current `claude/*` refs (branch -> sha); `None` before the first answer.
    refs: Option<BTreeMap<String, String>>,
    /// Per branch: the sha whose commits were read.
    read: HashMap<String, String>,
    summaries: HashMap<String, Vec<SessionSummary>>,
    /// The default branch, read once: `None` before the read, `Some(None)` when unknown.
    default_branch: Option<Option<BranchName>>,
    last_change: i64,
    skip_until: i64,
    /// The repository activity read: its ETag and the time it is left alone until.
    act_etag: Option<String>,
    act_skip: i64,
}

#[derive(PartialEq)]
struct Memo {
    state: &'static str,
    last_commit_at: i64,
    commits: u32,
}

/// Where and as what an adopted row is inserted.
struct Place {
    parent: Option<SessionId>,
    profile: String,
    state: &'static str,
    light: Light,
}

/// Light of an activity state, as the built-in rules give it.
fn state_light(state: &str) -> Light {
    match state {
        "cloud_active" => Light::Green,
        // quiet (no push for under 24 h) is not "review": push age says nothing about the turn
        _ => Light::Grey,
    }
}

enum Fetched {
    NotModified,
    Fresh(Option<String>, String),
}

enum Fail {
    /// 404: this one repository is not readable.
    Missing,
    /// Rate limit, `gh` down, network, anything else: back off.
    Backoff(String),
    /// 403 on a read that may fail alone (soft): the reason, with the SSO hint if any.
    Denied(String),
}

impl<E: Exec + 'static> CloudDiscoverySource<E> {
    pub fn new(
        id: String,
        runner: Arc<Runner<E>>,
        db: Db,
        now: Arc<dyn Fn() -> i64 + Send + Sync>,
    ) -> Self {
        Self {
            id,
            runner,
            db,
            now,
            repos: vec![],
            scan_account: true,
            adopt_max_age_secs: 3 * 24 * 3600,
            status_ref: false,
            profile: "default".into(),
            scopes: vec![],
            serves: vec![],
            api_served: Arc::default(),
            call_timeout: Duration::from_secs(20),
            scope: neil_core::scope_filter::ScopeFilter::noop_fn(),
            state: Mutex::default(),
        }
    }

    fn st(&self) -> std::sync::MutexGuard<'_, St> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn configured(&self) -> HashSet<String> {
        self.repos.iter().map(|r| r.to_ascii_lowercase()).collect()
    }

    /// One conditional `gh api -i` read.
    async fn get(&self, path: ApiPath, etag: Option<&str>) -> Result<Fetched, Fail> {
        self.get_x(path, etag, false).await
    }

    /// Like [`Self::get`]; with `soft`, a 403 is `Denied` (that read alone fails), not a back-off.
    async fn get_x(&self, path: ApiPath, etag: Option<&str>, soft: bool) -> Result<Fetched, Fail> {
        let etag = etag.and_then(|e| Etag::new(e).ok());
        let run = self.runner.run(Shape::GhApiGet { path, etag });
        let o = match tokio::time::timeout(self.call_timeout, run).await {
            Err(_) => return Err(Fail::Backoff("timeout".into())),
            Ok(Err(e)) => {
                let e = GhError::Runner(e);
                return Err(Fail::Backoff(
                    e.unavailable()
                        .map_or_else(|| e.to_string(), str::to_string),
                ));
            }
            Ok(Ok(o)) => o,
        };
        let r = neil_subscribe::github::parse_http(&o.stdout).map_err(Fail::Backoff)?;
        match r.status {
            304 => Ok(Fetched::NotModified),
            200..=299 => Ok(Fetched::Fresh(r.etag, r.body.to_string())),
            404 => Err(Fail::Missing),
            403 if soft => {
                let sso = cd::http_header(&o.stdout, "x-github-sso");
                Err(Fail::Denied(sso.map_or_else(
                    || "HTTP 403".to_string(),
                    |h| format!("HTTP 403, x-github-sso: {h}"),
                )))
            }
            403 | 429 => {
                // The wait GitHub asks for: `Retry-After` (secondary limit), else the reset
                // time of an exhausted primary limit.
                let num = |h: &str| cd::http_header(&o.stdout, h)?.parse::<i64>().ok();
                let wait = num("retry-after").or_else(|| {
                    (num("x-ratelimit-remaining") == Some(0))
                        .then(|| num("x-ratelimit-reset"))
                        .flatten()
                        .map(|at| at - (self.now)())
                });
                if let Some(w) = wait {
                    self.st().retry_after = Some(w.clamp(1, RETRY_AFTER_MAX));
                }
                Err(Fail::Backoff(format!("HTTP {} (rate limit?)", r.status)))
            }
            401 => Err(Fail::Backoff(
                "gh is not authenticated: run `gh auth login`".into(),
            )),
            c => Err(Fail::Backoff(format!("HTTP {c}"))),
        }
    }

    /// The login of the `gh` user (read once); `None` when it is not a usable name.
    async fn login(&self) -> Result<Option<Login>, Fail> {
        if self.st().login.is_none() {
            let Fetched::Fresh(_, body) = self.get(ApiPath::User, None).await? else {
                return Ok(None);
            };
            let login = cd::parse_user_login(&body)
                .filter(|l| Login::new(l).is_ok())
                .ok_or_else(|| Fail::Backoff("gh api user: no login".into()))?;
            self.st().login = Some(login);
        }
        let l = self.st().login.clone().unwrap_or_default();
        Ok(Login::new(&l).ok())
    }

    /// Account scan: the login (once), then the user's event feed. Feeds `account` / `own`.
    async fn scan_events(&self, now: i64) -> Result<(), Fail> {
        let Some(login) = self.login().await? else {
            return Ok(());
        };
        let etag = self.st().events_etag.clone();
        let fetched = self
            .get(ApiPath::UserEvents(login), etag.as_deref())
            .await?;
        let mut st = self.st();
        if let Fetched::Fresh(etag, body) = fetched {
            st.events_etag = etag;
            for PushedRef { repo, branch } in cd::parse_user_events(&body) {
                let lc = repo.to_ascii_lowercase();
                st.account.insert(lc.clone(), (repo, now));
                if st.own.insert((lc.clone(), branch), now).is_none() {
                    // a new push: look at the repository now, whatever its idle history
                    st.repos.entry(lc).or_default().last_change = now;
                }
            }
        }
        st.account.retain(|_, (_, t)| now - *t < ACCOUNT_REPO_TTL);
        st.own.retain(|_, t| now - *t < ACCOUNT_REPO_TTL);
        Ok(())
    }

    /// Profile of a discovered session of `repo` (`None`: out of every scope, or not a
    /// repository `neil.toml` lists: not adopted).
    fn route_of(&self, repo: &str) -> Option<String> {
        if !(self.scope)().configured_allows(repo) {
            return None;
        }
        let p: Vec<_> = self
            .scopes
            .iter()
            .map(|(n, s)| (n.clone(), Some(s.clone())))
            .collect();
        cd::route(&p, &self.profile, repo)
    }

    fn serves_profile(&self, p: &str) -> bool {
        p == self.profile || self.serves.iter().any(|s| s == p)
    }

    /// Repositories of the cloud rows this source follows (Neil-started and adopted).
    fn row_repos(&self, now: i64) -> Vec<String> {
        let rows = self.db.list_sessions(SessionFilter::default());
        let scope = (self.scope)();
        let mut rows: Vec<_> = rows
            .into_iter()
            .flatten()
            .filter(|r| {
                r.location == "cloud"
                    && r.cloud_session_id.is_some()
                    && self.serves_profile(&r.profile)
                    && scope.visible_at(&r.profile, &r.location, r.repo.as_deref())
                    && now - r.updated_at < ACCOUNT_REPO_TTL
            })
            .collect();
        neil_core::sort::by_key(&mut rows, |r| std::cmp::Reverse(r.updated_at));
        rows.into_iter().filter_map(|r| r.repo).collect()
    }

    /// Repositories to look at: configured, those of followed rows, scoped (exact, then
    /// enumerated), then account-found (newest first).
    fn watch_list(&self, now: i64) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = vec![];
        let add = |out: &mut Vec<(String, String)>, r: &str| {
            let lc = r.to_ascii_lowercase();
            if !out.iter().any(|(l, _)| *l == lc) {
                out.push((lc, r.to_string()));
            }
        };
        for r in &self.repos {
            add(&mut out, r);
        }
        for r in self.row_repos(now) {
            add(&mut out, &r);
        }
        let patterns = || self.scopes.iter().flat_map(|(_, p)| p.iter());
        for p in patterns().filter(|p| cd::is_exact_repo(p)) {
            add(&mut out, p);
        }
        let st = self.st();
        for p in patterns()
            .filter(|p| !cd::is_exclude(p))
            .filter_map(|p| p.strip_suffix("/*"))
        {
            for r in st
                .owners
                .get(&p.to_ascii_lowercase())
                .iter()
                .flat_map(|o| &o.repos)
            {
                add(&mut out, r);
            }
        }
        let mut acc: Vec<_> = st.account.iter().collect();
        neil_core::sort::by(&mut acc, |a, b| b.1.1.cmp(&a.1.1).then(a.0.cmp(b.0)));
        for (lc, (name, _)) in acc {
            if !out.iter().any(|(l, _)| l == lc) && self.route_of(name).is_some() {
                out.push((lc.clone(), name.clone()));
            }
        }
        out.truncate(MAX_REPOS);
        out
    }

    /// `owner/*` scopes: list the repositories pushed to lately, once per `OWNER_EVERY`.
    /// A failure of one owner is remembered and logged, never a back-off.
    async fn enumerate_scopes(&self, now: i64) -> Result<(), Fail> {
        let owners: Vec<&str> = self
            .scopes
            .iter()
            .flat_map(|(_, p)| p.iter())
            .filter(|p| !cd::is_exclude(p))
            .filter_map(|p| p.strip_suffix("/*"))
            .collect();
        for owner in owners {
            let lc = owner.to_ascii_lowercase();
            if self.st().owners.get(&lc).is_some_and(|o| now < o.next) {
                continue;
            }
            let res = self.list_owner(owner).await;
            let mut st = self.st();
            let o = st.owners.entry(lc.clone()).or_default();
            o.next = now + OWNER_EVERY;
            let why = match res {
                Ok(body) => {
                    o.repos = cd::parse_owner_repos(&body, now - self.adopt_max_age_secs);
                    None
                }
                Err(Fail::Backoff(w)) => {
                    o.next = 0;
                    return Err(Fail::Backoff(w));
                }
                Err(Fail::Missing) => Some("not found (HTTP 404)".to_string()),
                Err(Fail::Denied(w)) => Some(w),
            };
            if let Some(w) = &why {
                o.repos.clear();
                if st.scope_errors.get(&lc) != Some(w) {
                    tracing::warn!("cloud discovery: cannot list repositories of {owner}: {w}");
                }
            }
            match why {
                Some(w) => st.scope_errors.insert(lc, w),
                None => st.scope_errors.remove(&lc),
            };
        }
        Ok(())
    }

    /// The repository list of `owner`: as an organization, else as a user.
    async fn list_owner(&self, owner: &str) -> Result<String, Fail> {
        let Ok(o) = Login::new(owner) else {
            return Err(Fail::Denied(format!(
                "{owner:?} is not a GitHub owner name"
            )));
        };
        let me = self.login().await?;
        let fetched = match self.get_x(ApiPath::OrgRepos(o.clone()), None, true).await {
            Err(Fail::Missing)
                if me
                    .as_ref()
                    .is_some_and(|m| m.as_str().eq_ignore_ascii_case(owner)) =>
            {
                self.get_x(ApiPath::UserRepos, None, true).await
            }
            Err(Fail::Missing) => self.get_x(ApiPath::OwnerRepos(o), None, true).await,
            r => r,
        }?;
        match fetched {
            Fetched::Fresh(_, body) => Ok(body),
            Fetched::NotModified => Ok("[]".into()),
        }
    }

    /// Is repository `lc` due for a read now? Registers it; `act` picks the activity back-off.
    fn due(&self, lc: &str, name: &str, now: i64, act: bool) -> bool {
        let mut st = self.st();
        let tick = st.tick;
        let r = st.repos.entry(lc.to_string()).or_default();
        if r.name.is_empty() {
            r.name = name.to_string();
            if r.last_change == 0 {
                r.last_change = now;
            }
        }
        let skip = if act { r.act_skip } else { r.skip_until };
        !(now < skip || (now - r.last_change > IDLE_AFTER && !tick.is_multiple_of(IDLE_EVERY)))
    }

    /// `repos/<r>/activity?actor=<login>`: the `claude/*` branches the user pushed, which is
    /// what makes a branch theirs (the event feed lags by hours). No answer: no info.
    async fn refresh_activity(
        &self,
        lc: &str,
        name: &str,
        login: &Login,
        now: i64,
    ) -> Result<(), Fail> {
        let Ok(slug) = name.parse::<RepoSlug>() else {
            return Ok(());
        };
        if !self.due(lc, name, now, true) {
            return Ok(());
        }
        let etag = self.st().repos.get(lc).and_then(|r| r.act_etag.clone());
        let path = ApiPath::RepoActivity(slug, login.clone());
        match self.get_x(path, etag.as_deref(), true).await {
            Ok(Fetched::NotModified) => {}
            Ok(Fetched::Fresh(etag, body)) => {
                let mut st = self.st();
                for (b, ts) in cd::parse_repo_activity(&body, login.as_str()) {
                    let prev = st.own.get(&(lc.to_string(), b.clone())).copied();
                    if prev.is_none_or(|p| ts > p) {
                        st.own.insert((lc.to_string(), b), ts);
                        // a new push: look at the repository now, whatever its idle history
                        st.repos.entry(lc.to_string()).or_default().last_change = now;
                    }
                }
                st.repos.entry(lc.to_string()).or_default().act_etag = etag;
            }
            Err(Fail::Missing | Fail::Denied(_)) => {
                if let Some(r) = self.st().repos.get_mut(lc) {
                    r.act_skip = now + MISSING_WAIT;
                }
            }
            Err(f @ Fail::Backoff(_)) => return Err(f),
        }
        Ok(())
    }

    /// `matching-refs` of one repository; updates its cached refs. Returns the branches that
    /// vanished, with the summaries they had.
    async fn refresh_refs(
        &self,
        lc: &str,
        name: &str,
        now: i64,
    ) -> Result<Vec<(String, Vec<SessionSummary>)>, Fail> {
        let Ok(slug) = name.parse::<RepoSlug>() else {
            return Ok(vec![]);
        };
        if !self.due(lc, name, now, false) {
            return Ok(vec![]);
        }
        let etag = self.st().repos.get(lc).and_then(|r| r.etag.clone());
        let fetched = match self.get(ApiPath::ClaudeRefs(slug), etag.as_deref()).await {
            Ok(f) => f,
            Err(Fail::Missing) => {
                if let Some(r) = self.st().repos.get_mut(lc) {
                    r.skip_until = now + MISSING_WAIT;
                }
                return Ok(vec![]);
            }
            Err(f) => return Err(f),
        };
        let Fetched::Fresh(etag, body) = fetched else {
            return Ok(vec![]);
        };
        let new: BTreeMap<String, String> = cd::parse_refs(&body).into_iter().gather();
        let mut st = self.st();
        let r = st.repos.entry(lc.to_string()).or_default();
        r.etag = etag;
        let mut gone = vec![];
        if let Some(old) = &r.refs {
            for b in old.keys().filter(|b| !new.contains_key(*b)) {
                gone.push((b.clone(), r.summaries.remove(b).unwrap_or_default()));
                r.read.remove(b);
            }
            if *old != new {
                r.last_change = now;
            }
        }
        r.refs = Some(new);
        Ok(gone)
    }

    /// Leftover `claude/*/neil-status/*` branches: delete once per run, only through a
    /// checkout Neil already knows for that repository, and only a ref whose id is a cloud
    /// session row of a profile this source serves. In a shared repository the refs of
    /// other people (and of other profiles) are never deleted.
    async fn clean_leftovers(&self, lc: &str, branches: Vec<String>) {
        for b in branches {
            let Some(id) = cd::status_branch_id(&b) else {
                continue;
            };
            let key = (lc.to_string(), b.clone());
            if self.st().cleaned.contains(&key) {
                continue;
            }
            let Ok(session) = CloudSessionRef::new(&format!("session_{id}")) else {
                continue;
            };
            let own = self.row_of_id(id).is_some_and(|r| {
                r.location == "cloud"
                    && r.repo
                        .as_deref()
                        .is_some_and(|x| x.eq_ignore_ascii_case(lc))
                    && self.serves_profile(&r.profile)
                    && !crate::cloud_api_source::served(&self.api_served, &r.profile)
            });
            // Only repositories Neil already has a session checkout for.
            if !own || self.checkout_of(lc).is_none() {
                continue;
            }
            let Ok(repo) = lc.parse::<RepoSlug>() else {
                continue;
            };
            self.st().cleaned.insert(key);
            // API delete: no git subprocess, so no repo-local git config is trusted (SA-26).
            let run = self.runner.run(Shape::GhApiDeleteStatus { repo, session });
            let _ = tokio::time::timeout(self.call_timeout, run).await;
        }
    }

    /// A working directory of any (archived too) session on repository `lc`.
    fn checkout_of(&self, lc: &str) -> Option<SafeDir> {
        let all = self
            .db
            .list_sessions(SessionFilter {
                include_archived: true,
                ..SessionFilter::default()
            })
            .ok()?;
        all.iter()
            .filter(|s| {
                s.repo
                    .as_deref()
                    .is_some_and(|r| r.eq_ignore_ascii_case(lc))
            })
            .filter_map(|s| s.work_dir.as_deref())
            .find_map(|d| {
                let d = Path::new(d);
                SafeDir::new(d, &[d.to_path_buf()]).ok()
            })
    }

    /// Branches whose commits are not read for their current sha yet, oldest repo first: the
    /// user's own pushes, and every branch of a configured repository (read only, so a session
    /// Neil already follows there is found; reading does not adopt).
    fn pending_reads(&self) -> Vec<(String, String, String, String)> {
        let configured = self.configured();
        let st = self.st();
        let mut v: Vec<_> = st
            .repos
            .iter()
            .flat_map(|(lc, r)| {
                r.refs
                    .iter()
                    .flatten()
                    .filter(|(b, sha)| {
                        !b.starts_with(cd::BRANCH_PREFIX)
                            && r.read.get(*b) != Some(*sha)
                            && (configured.contains(lc)
                                || st.own.contains_key(&(lc.clone(), (*b).clone())))
                    })
                    .map(move |(b, sha)| (lc.clone(), r.name.clone(), b.clone(), sha.clone()))
            })
            .collect();
        v.sort();
        v.truncate(MAX_COMMIT_READS);
        v
    }

    async fn read_commits(
        &self,
        lc: &str,
        name: &str,
        branch: &str,
        sha: &str,
    ) -> Result<(), Fail> {
        let (Ok(slug), Ok(b)) = (name.parse::<RepoSlug>(), ClaudeBranch::new(branch)) else {
            // unreadable name: never retry it
            if let Some(r) = self.st().repos.get_mut(lc) {
                r.read.insert(branch.to_string(), sha.to_string());
            }
            return Ok(());
        };
        // only what the branch is ahead of the default branch is its own history
        let base = self.default_branch(lc, &slug).await?;
        let mut compared = None;
        if let Some(base) = base {
            let cmp = |p: u32| ApiPath::Compare(slug.clone(), base.clone(), b.clone(), p);
            match self.get(cmp(1), None).await {
                Ok(Fetched::Fresh(_, first)) => {
                    let total = cd::parse_compare_total(&first).unwrap_or(0);
                    if total <= COMPARE_PAGE {
                        compared = Some(cd::parse_compare(&first, name, branch));
                    } else {
                        // the oldest commits come first: read the newest pages instead
                        let last = total.div_ceil(COMPARE_PAGE) as u32;
                        let mut pages = vec![];
                        let mut ok = true;
                        for p in [last, last - 1] {
                            let short = pages.first().is_none_or(|b: &String| {
                                (cd::compare_page_len(b) as u64) < COMPARE_PAGE
                            });
                            if p == last - 1 && !short {
                                continue;
                            }
                            if p == 1 {
                                pages.push(first.clone());
                                continue;
                            }
                            match self.get(cmp(p), None).await {
                                Ok(Fetched::Fresh(_, body)) => pages.push(body),
                                Ok(Fetched::NotModified) | Err(Fail::Missing) => {
                                    ok = false;
                                    break;
                                }
                                Err(e) => return Err(e),
                            }
                        }
                        if ok {
                            let refs: Vec<&str> = pages.iter().map(String::as_str).collect();
                            compared = Some(cd::parse_compare_pages(&refs, name, branch));
                        }
                    }
                }
                Ok(Fetched::NotModified) => return Ok(()),
                Err(Fail::Missing) => {}
                Err(e) => return Err(e),
            }
        }
        let s = match compared {
            Some(s) => s,
            None => {
                let fetched = match self.get(ApiPath::BranchCommits(slug, b), None).await {
                    Err(Fail::Missing) => {
                        if let Some(r) = self.st().repos.get_mut(lc) {
                            r.read.insert(branch.to_string(), sha.to_string());
                        }
                        return Ok(());
                    }
                    r => r?,
                };
                let Fetched::Fresh(_, body) = fetched else {
                    return Ok(());
                };
                cd::parse_commits(&body, name, branch)
            }
        };
        let mut st = self.st();
        if let Some(r) = st.repos.get_mut(lc) {
            r.read.insert(branch.to_string(), sha.to_string());
            r.summaries.insert(branch.to_string(), s);
        }
        Ok(())
    }

    /// The default branch of a repository, read once (`repos/{r}`); `None` when unknown.
    async fn default_branch(&self, lc: &str, slug: &RepoSlug) -> Result<Option<BranchName>, Fail> {
        if let Some(d) = self
            .st()
            .repos
            .get(lc)
            .and_then(|r| r.default_branch.clone())
        {
            return Ok(d);
        }
        let found = match self.get(ApiPath::Repo(slug.clone()), None).await {
            Ok(Fetched::Fresh(_, body)) => {
                cd::parse_default_branch(&body).and_then(|d| BranchName::new(&d).ok())
            }
            Ok(Fetched::NotModified) | Err(Fail::Missing) => None,
            Err(e) => return Err(e),
        };
        if let Some(r) = self.st().repos.get_mut(lc) {
            r.default_branch = Some(found.clone());
        }
        Ok(found)
    }

    fn row_of(&self, s: &SessionSummary) -> Option<SessionRow> {
        match &s.session_id {
            Some(id) => self.db.find_by_cloud_session_id(id).ok().flatten(),
            None => self.db.find_by_discovery_key(&s.key).ok().flatten(),
        }
    }

    /// Adopt / update the sessions of one branch (pure database work, no `gh`).
    fn process_branch(
        &self,
        repo: &str,
        branch: &str,
        group: &[SessionSummary],
        owned: bool,
        now: i64,
        out: &mut Vec<NewEvent>,
    ) {
        let rows: Vec<Option<SessionRow>> = group.iter().map(|s| self.row_of(s)).collect();
        // a session of the group that Neil follows already makes its siblings the user's
        let owned = owned || rows.iter().flatten().any(|r| r.archived_at.is_none());
        // a session Neil started (or adopted earlier by hand) is the root; else the oldest
        let known = |s: &SessionSummary| {
            group
                .iter()
                .position(|g| g.key == s.key)
                .and_then(|i| rows[i].as_ref())
                .is_some_and(|r| !cd::is_adopted(&r.prompt_sha))
        };
        let Some(root) = cd::root_index(group, known) else {
            return;
        };
        let root_row = rows[root].as_ref().filter(|r| r.archived_at.is_none());
        let mut root_id: Option<SessionId> = root_row.map(|r| r.id.clone());
        let root_profile = root_row.map(|r| r.profile.clone());
        let order = std::iter::once(root).chain((0..group.len()).filter(|i| *i != root));
        for i in order {
            let s = &group[i];
            let state = cd::group_state(group, i, now);
            let id = match &rows[i] {
                Some(r) if r.archived_at.is_some() => continue,
                Some(r) => {
                    if r.location != "cloud" || r.status != SessionStatus::Exited {
                        continue;
                    }
                    r.id.clone()
                }
                None => {
                    if !owned || now - s.last_commit_at > self.adopt_max_age_secs {
                        continue;
                    }
                    let parent = (i != root).then(|| root_id.clone()).flatten();
                    // a sibling goes where its root is; a root where the scopes say
                    let profile = match (&parent, &root_profile) {
                        (Some(_), Some(p)) => Some(p.clone()),
                        _ => self.route_of(repo),
                    };
                    let Some(profile) = profile else { continue };
                    // the API lists this login's sessions: it adopts, not the branch scan
                    if crate::cloud_api_source::served(&self.api_served, &profile) {
                        continue;
                    }
                    let place = Place {
                        parent,
                        profile,
                        state,
                        light: state_light(state),
                    };
                    let Some(id) = self.adopt(repo, branch, s, place) else {
                        continue;
                    };
                    let url = s
                        .session_id
                        .as_deref()
                        .and_then(neil_core::claude_ai::session_url)
                        .unwrap_or_else(|| format!("https://github.com/{repo}/tree/{branch}"));
                    out.push(NewEvent {
                        session_id: id.clone(),
                        kind: "session.discovered".into(),
                        data: serde_json::json!({"repo": repo, "branch": branch, "url": url}),
                    });
                    id
                }
            };
            if i == root && root_id.is_none() {
                root_id = Some(id.clone());
            }
            let current = rows[i].as_ref().map(|r| r.state.as_str());
            // a PR / the branch being gone is the result; activity does not undo it
            if matches!(current, Some("cloud_pr" | "cloud_done")) {
                continue;
            }
            // the hook's busy / idle is the better signal while the status ref is on
            if self.status_ref && matches!(current, Some("cloud_busy" | "cloud_idle")) {
                continue;
            }
            // so is the state the `cloud_api` source reads from the service
            if current.is_some_and(crate::cloud_api_source::api_state)
                && rows[i]
                    .as_ref()
                    .is_some_and(|r| crate::cloud_api_source::served(&self.api_served, &r.profile))
            {
                continue;
            }
            let memo = Memo {
                state,
                last_commit_at: s.last_commit_at,
                commits: s.commits,
            };
            let mut st = self.st();
            let changed = match st.memo.get(&id) {
                Some(m) => *m != memo,
                None => current != Some(state),
            };
            st.memo.insert(id.clone(), memo);
            drop(st);
            if changed {
                out.push(activity(&id, branch, s, state));
            }
        }
    }

    /// Insert the row of a discovered session.
    fn adopt(
        &self,
        repo: &str,
        branch: &str,
        s: &SessionSummary,
        place: Place,
    ) -> Option<SessionId> {
        let id = SessionId::new();
        // The last commit says what the session did; the branch is in the inspector.
        let subject: String = s
            .last_subject
            .replace("claude/", "")
            .chars()
            .take(TITLE_MAX)
            .collect();
        let subject = if subject.trim().is_empty() {
            branch.replace("claude/", "")
        } else {
            subject
        };
        let row = SessionRow {
            id: id.clone(),
            parent_id: place.parent,
            env_id: "default".into(),
            repo: Some(repo.to_string()),
            title: subject,
            status: SessionStatus::Exited,
            state: place.state.into(),
            light: place.light,
            pid: None,
            cloud_session_id: s.session_id.clone(),
            prompt_sha: if s.session_id.is_some() {
                cd::ADOPTED_MARK.into()
            } else {
                s.key.clone()
            },
            created_at: s.first_commit_at,
            updated_at: s.last_commit_at,
            archived_at: None,
            profile: place.profile,
            location: "cloud".into(),
            work_dir: None,
            agent: "claude".into(),
        };
        self.db.insert_session(&row).ok()?;
        Some(id)
    }

    /// The row of cloud session `id` (the part after `session_` / `cse_`), archived too.
    fn row_of_id(&self, id: &str) -> Option<SessionRow> {
        self.db
            .find_by_cloud_session_id(&format!("session_{id}"))
            .ok()
            .flatten()
    }

    /// Status refs currently listed per repository: (lc, name, id, sha).
    fn status_refs(&self) -> Vec<(String, String, String, String)> {
        let st = self.st();
        let mut v: Vec<_> = st
            .repos
            .iter()
            .flat_map(|(lc, r)| {
                r.refs.iter().flatten().filter_map(move |(b, sha)| {
                    let id = cd::status_branch_id(b)?;
                    Some((lc.clone(), r.name.clone(), id.to_string(), sha.clone()))
                })
            })
            .collect();
        v.sort();
        v
    }

    /// Read `status.json` of every status ref whose sha changed, for sessions Neil knows (a
    /// row exists) and for children a known session names. Unknown refs are never read.
    async fn read_statuses(&self, now: i64) -> Result<(), Fail> {
        let mut budget = MAX_STATUS_READS;
        for _ in 0..3 {
            let refs = self.status_refs();
            // children named by statuses read so far, per repository
            let wanted: HashSet<(String, String)> = self
                .st()
                .statuses
                .iter()
                .filter_map(|((lc, _), s)| s.status.as_ref().map(|s| (lc, s)))
                .flat_map(|(lc, s)| s.children.iter().map(|c| (lc.clone(), c.clone())))
                .collect();
            let todo: Vec<_> = refs
                .into_iter()
                .filter(|(lc, _, id, sha)| {
                    self.st()
                        .statuses
                        .get(&(lc.clone(), id.clone()))
                        .is_none_or(|s| s.sha != *sha)
                        && (self.row_of_id(id).is_some_and(|r| r.archived_at.is_none())
                            || wanted.contains(&(lc.clone(), id.clone())))
                })
                .take(budget)
                .collect();
            if todo.is_empty() {
                break;
            }
            budget -= todo.len();
            for (lc, name, id, sha) in todo {
                let (Ok(slug), Ok(session)) = (
                    name.parse::<RepoSlug>(),
                    CloudSessionRef::new(&format!("session_{id}")),
                ) else {
                    continue;
                };
                let status = match self.get(ApiPath::StatusFile(slug, session), None).await {
                    Ok(Fetched::Fresh(_, body)) => cloud_hook::parse_status(&body),
                    Ok(Fetched::NotModified) | Err(Fail::Missing) => None,
                    Err(f) => return Err(f),
                };
                self.st().statuses.insert(
                    (lc, id),
                    StatusSt {
                        sha,
                        status,
                        changed_at: now,
                        emitted: None,
                    },
                );
            }
            if budget == 0 {
                break;
            }
        }
        Ok(())
    }

    /// True when `ancestor` is `id` or one of its ancestors.
    fn is_ancestor(&self, ancestor: &SessionId, id: &SessionId) -> bool {
        let mut cur = Some(id.clone());
        for _ in 0..64 {
            let Some(c) = cur else { return false };
            if c == *ancestor {
                return true;
            }
            cur = self
                .db
                .get_session(&c)
                .ok()
                .and_then(|r| r.parent_id.clone());
        }
        true
    }

    /// Effects of the statuses (database work only): events, true parent links, rows of
    /// children that have a status ref but no commit yet.
    fn apply_statuses(&self, now: i64, out: &mut Vec<NewEvent>) {
        let mut items: Vec<_> = self
            .st()
            .statuses
            .iter()
            .filter_map(|((lc, id), s)| {
                Some((lc.clone(), id.clone(), s.status.clone()?, s.sha.clone()))
            })
            .collect();
        neil_core::sort::by(&mut items, |a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
        for (lc, id, status, sha) in items {
            let Some(row) = self.row_of_id(&id) else {
                continue;
            };
            if row.archived_at.is_some() || row.location != "cloud" {
                continue;
            }
            let repo = row.repo.clone().unwrap_or_else(|| lc.clone());
            for c in &status.children {
                if *c == id {
                    continue;
                }
                match self.row_of_id(c) {
                    Some(k) if k.archived_at.is_none() => {
                        if k.parent_id.as_ref() != Some(&row.id)
                            && !self.is_ancestor(&k.id, &row.id)
                        {
                            let _ = self.db.set_parent(&k.id, Some(&row.id));
                        }
                    }
                    Some(_) => {}
                    None => {
                        // a child with a status ref but no commit yet
                        let listed = self.st().statuses.contains_key(&(lc.clone(), c.clone()))
                            || self
                                .status_refs()
                                .iter()
                                .any(|(l, _, i, _)| *l == lc && i == c);
                        if !listed {
                            continue;
                        }
                        let s = SessionSummary {
                            key: format!("status:{lc}#{c}"),
                            session_id: Some(format!("session_{c}")),
                            first_commit_at: now,
                            last_commit_at: now,
                            commits: 0,
                            last_subject: "no commit yet".into(),
                        };
                        let place = Place {
                            parent: Some(row.id.clone()),
                            profile: row.profile.clone(),
                            state: "discovered",
                            light: Light::Grey,
                        };
                        if let Some(kid) = self.adopt(&repo, "cloud", &s, place) {
                            out.push(NewEvent {
                                session_id: kid,
                                kind: "session.discovered".into(),
                                data: serde_json::json!({
                                    "repo": repo,
                                    "branch": "",
                                    "url": neil_core::claude_ai::session_url(&format!("session_{c}")),
                                }),
                            });
                        }
                    }
                }
            }
            // never over the result of the session
            let want = if row.state == "cloud_pr" {
                "cloud_pr"
            } else {
                status.cloud_state()
            };
            if row.status != SessionStatus::Exited {
                continue;
            }
            let mut st = self.st();
            let Some(entry) = st.statuses.get_mut(&(lc.clone(), id.clone())) else {
                continue;
            };
            let changed = match &entry.emitted {
                Some((s, w)) => *s != sha || *w != want,
                None => row.state != want,
            };
            entry.emitted = Some((sha.clone(), want));
            drop(st);
            if changed {
                out.push(NewEvent {
                    session_id: row.id.clone(),
                    kind: "session.cloud_status".into(),
                    data: serde_json::json!({
                        "state": want,
                        "hook_state": status.state,
                        "children": status.children,
                        "subagents": status.subagents,
                        "ref": cd::status_branch(&id),
                    }),
                });
            }
        }
    }

    /// Delete the status refs of sessions Neil owns (a row exists, same repository) that are
    /// done, archived or untouched for 7 days. Refs of unknown sessions are never touched.
    /// Forgets statuses whose ref is gone.
    async fn sweep_statuses(&self, now: i64) {
        let refs = self.status_refs();
        {
            let live: HashSet<(String, String)> = refs
                .iter()
                .map(|(l, _, i, _)| (l.clone(), i.clone()))
                .collect();
            let mut st = self.st();
            st.statuses.retain(|k, _| live.contains(k));
            st.status_deleted.retain(|k| live.contains(k));
        }
        for (lc, name, id, sha) in refs {
            let key = (lc.clone(), id.clone());
            let Some(row) = self.row_of_id(&id) else {
                continue;
            };
            if row.location != "cloud"
                || !row
                    .repo
                    .as_deref()
                    .is_some_and(|r| r.eq_ignore_ascii_case(&lc))
            {
                continue;
            }
            let (done, old) = {
                let st = self.st();
                let s = st.statuses.get(&key);
                (
                    s.and_then(|s| s.status.as_ref())
                        .is_some_and(|s| s.state == "done"),
                    s.is_some_and(|s| s.sha == sha && now - s.changed_at > STATUS_MAX_AGE),
                )
            };
            if !(done || old || row.archived_at.is_some())
                || self.st().status_deleted.contains(&key)
            {
                continue;
            }
            let (Ok(repo), Ok(session)) = (
                name.parse::<RepoSlug>(),
                CloudSessionRef::new(&format!("session_{id}")),
            ) else {
                continue;
            };
            self.st().status_deleted.insert(key);
            let run = self.runner.run(Shape::GhApiDeleteStatus { repo, session });
            let _ = tokio::time::timeout(self.call_timeout, run).await;
        }
    }

    /// Adopted rows (never Neil-started ones): out of every scope -> left (the view filter hides it),
    /// in another profile's scope -> moved, finished and older than the adopt age -> archived. DB only.
    fn cleanup(&self, now: i64) {
        let Ok(rows) = self.db.list_sessions(SessionFilter::default()) else {
            return;
        };
        for r in rows {
            if !cd::is_adopted(&r.prompt_sha)
                || r.location != "cloud"
                || r.status != SessionStatus::Exited
                || !self.serves_profile(&r.profile)
                || crate::cloud_api_source::served(&self.api_served, &r.profile)
            {
                continue;
            }
            if let Some(repo) = r.repo.as_deref().filter(|_| !self.scopes.is_empty()) {
                // Out of every scope: left as it is (hiding is the view filter's job, never
                // an archive); in another profile's scope: moved.
                if let Some(p) = self.route_of(repo).filter(|p| *p != r.profile) {
                    let _ = self.db.set_profile(&r.id, &p);
                }
            }
            // `updated_at` moves with every state change; the last commit is the better age
            let last = self
                .st()
                .memo
                .get(&r.id)
                .map_or(r.updated_at, |m| m.last_commit_at);
            let finished = matches!(
                r.state.as_str(),
                "discovered" | "cloud_stale" | "cloud_done" | "cloud_quiet"
            );
            if finished && now - last > self.adopt_max_age_secs {
                let _ = self.db.archive(&r.id, now);
            }
        }
    }

    /// One read of one repository failed. `None`: skip it this poll and go on (its error is
    /// kept and logged once per change). `Some`: stop and back off, because GitHub named a
    /// wait (rate limit) or the read before it failed too (`gh` or the network is down).
    fn skip_or_fail(
        &self,
        repo: &str,
        why: String,
        streak: &mut u32,
        now: i64,
    ) -> Option<SourceError> {
        *streak += 1;
        if *streak > 1 || self.st().retry_after.is_some() {
            return Some(self.failed(why, now));
        }
        if self.st().repo_errors.get(repo) != Some(&why) {
            tracing::warn!(
                "cloud discovery: {repo}: {why}; skipped, the other repositories are read"
            );
            self.st().repo_errors.insert(repo.into(), why);
        }
        None
    }

    /// Back off after a failed read: as long as GitHub asked for, else doubling.
    fn failed(&self, why: String, now: i64) -> SourceError {
        let mut st = self.st();
        let wait = match st.retry_after.take() {
            Some(w) => w,
            None => st
                .backoff
                .map_or(FIRST_WAIT, |(_, w)| (w * 2).clamp(FIRST_WAIT, MAX_WAIT)),
        };
        st.backoff = Some((now + wait, wait));
        SourceError::Failed(format!("cloud discovery: {why}; retry in {wait} s"))
    }
}

fn activity(id: &SessionId, branch: &str, s: &SessionSummary, state: &str) -> NewEvent {
    NewEvent {
        session_id: id.clone(),
        kind: "session.cloud_activity".into(),
        data: serde_json::json!({
            "branch": branch,
            "last_commit_at": s.last_commit_at,
            "commits": s.commits,
            "state": state,
        }),
    }
}

#[async_trait]
impl<E: Exec + 'static> Source for CloudDiscoverySource<E> {
    fn id(&self) -> &str {
        &self.id
    }

    async fn poll(&self) -> Result<Vec<NewEvent>, SourceError> {
        let now = (self.now)();
        {
            let mut st = self.st();
            if st.backoff.is_some_and(|(next, _)| now < next) {
                return Ok(vec![]);
            }
            st.tick += 1;
        }
        let mut out = vec![];
        if self.scan_account
            && let Err(Fail::Backoff(why)) = self.scan_events(now).await
        {
            return Err(self.failed(why, now));
        }
        if let Err(Fail::Backoff(why)) = self.enumerate_scopes(now).await {
            return Err(self.failed(why, now));
        }
        // Step 2: activity (who pushed) and refs of every watched repository.
        // A configured repository is watched always, but that does not make its branches the
        // user's: in a shared repository only the user's own pushes are adopted.
        let watch = self.watch_list(now);
        let mut login = None;
        if !watch.is_empty() {
            match self.login().await {
                Ok(l) => login = l,
                Err(Fail::Backoff(why)) => return Err(self.failed(why, now)),
                Err(_) => {}
            }
        }
        let mut gone_all: Vec<(String, Vec<SessionSummary>)> = vec![];
        // One repository failing is skipped (improve 8.3); see `skip_or_fail`.
        let mut streak = 0;
        for (lc, name) in watch {
            if let Some(l) = login.as_ref()
                && let Err(Fail::Backoff(why)) = self.refresh_activity(&lc, &name, l, now).await
            {
                match self.skip_or_fail(&lc, why, &mut streak, now) {
                    Some(e) => return Err(e),
                    None => continue,
                }
            }
            match self.refresh_refs(&lc, &name, now).await {
                Ok(gone) => gone_all.extend(gone),
                Err(Fail::Missing | Fail::Denied(_)) => {}
                Err(Fail::Backoff(why)) => match self.skip_or_fail(&lc, why, &mut streak, now) {
                    Some(e) => return Err(e),
                    None => continue,
                },
            }
            streak = 0;
            self.st().repo_errors.remove(&lc);
            let leftovers: Vec<String> = self
                .st()
                .repos
                .get(&lc)
                .and_then(|r| r.refs.as_ref())
                .map(|m| {
                    m.keys()
                        .filter(|b| b.starts_with(cd::BRANCH_PREFIX))
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            if !self.status_ref {
                self.clean_leftovers(&lc, leftovers).await;
            }
        }
        // Step 3: commits of the branches whose tip moved (capped per tick).
        let mut streak = 0;
        for (lc, name, branch, sha) in self.pending_reads() {
            match self.read_commits(&lc, &name, &branch, &sha).await {
                Err(Fail::Backoff(why)) => {
                    if let Some(e) = self.skip_or_fail(&lc, why, &mut streak, now) {
                        return Err(e);
                    }
                }
                _ => streak = 0,
            }
        }
        if self.status_ref
            && let Err(Fail::Backoff(why)) = self.read_statuses(now).await
        {
            return Err(self.failed(why, now));
        }
        // Steps 4-6: rows and events, from the cached summaries (time moves states on).
        for (branch, group) in gone_all {
            for s in &group {
                if let Some(r) = self.row_of(s)
                    && r.archived_at.is_none()
                    && r.location == "cloud"
                    && r.status == SessionStatus::Exited
                    && r.state != "cloud_done"
                {
                    let mut st = self.st();
                    let memo = Memo {
                        state: "cloud_done",
                        last_commit_at: s.last_commit_at,
                        commits: s.commits,
                    };
                    st.memo.insert(r.id.clone(), memo);
                    drop(st);
                    out.push(activity(&r.id, &branch, s, "cloud_done"));
                }
            }
        }
        let mut work: Vec<(String, String, Vec<SessionSummary>, bool)> = {
            let st = self.st();
            st.repos
                .iter()
                .flat_map(|(lc, r)| {
                    r.summaries.iter().map(|(b, g)| {
                        let owned = st.own.contains_key(&(lc.clone(), b.clone()));
                        (r.name.clone(), b.clone(), g.clone(), owned)
                    })
                })
                .collect()
        };
        neil_core::sort::by(&mut work, |a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
        // Database work: off the async worker (plan 5.7).
        crate::source::off_worker(|| {
            for (repo, branch, group, owned) in work {
                self.process_branch(&repo, &branch, &group, owned, now, &mut out);
            }
            if self.status_ref {
                self.apply_statuses(now, &mut out);
            }
        });
        if self.status_ref {
            self.sweep_statuses(now).await;
        }
        crate::source::off_worker(|| self.cleanup(now));
        self.st().backoff = None;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_runner::{Output, Redactor, Rendered, RunnerError, RunnerPolicy};
    use serde_json::{Value, json};
    use std::{
        collections::VecDeque,
        sync::atomic::{AtomicI64, Ordering},
    };

    const NOW: i64 = 1_800_000_000;
    const A: &str = "session_01AbCdEfGhIjKlMn";
    const B: &str = "session_01ZzYyXxWwVvUuTt";
    const C: &str = "session_01QqRrSsTtUuVvWw";
    const NM: &str = "HTTP/2.0 304 Not Modified\r\n\r\n";
    const USER: &str = "user";
    const EVENTS: &str = "users/octo/events?per_page=100";
    const REFS: &str = "repos/acme/api/git/matching-refs/heads/claude";
    const ACT: &str = "repos/acme/api/activity?actor=octo&time_period=month&per_page=100";
    const X: &str = "repos/acme/api/commits?sha=claude/x&per_page=50";
    const REPO: &str = "repos/acme/api";
    const CMP: &str = "repos/acme/api/compare/main...claude/x?per_page=50";

    /// Replies by `gh api` path (other shapes: by name). The last reply of a key repeats.
    #[derive(Default)]
    struct Fake {
        routes: Mutex<HashMap<String, VecDeque<String>>>,
        calls: Mutex<Vec<(String, Vec<String>)>>,
    }
    impl Fake {
        fn on(&self, key: &str, reply: &str) -> &Self {
            self.routes
                .lock()
                .unwrap()
                .entry(key.into())
                .or_default()
                .push_back(reply.into());
            self
        }
        fn count(&self, key: &str) -> usize {
            self.calls
                .lock()
                .unwrap()
                .iter()
                .filter(|(k, _)| k == key)
                .count()
        }
        fn keys(&self) -> Vec<String> {
            self.calls
                .lock()
                .unwrap()
                .iter()
                .map(|c| c.0.clone())
                .collect()
        }
    }
    struct Fx(Arc<Fake>);
    #[async_trait]
    impl Exec for Fx {
        async fn run(&self, r: &Rendered, _t: Duration) -> Result<Output, RunnerError> {
            let key = if r.shape() == "gh_api_get" {
                r.argv().last().cloned().unwrap_or_default()
            } else {
                r.shape().to_string()
            };
            self.0
                .calls
                .lock()
                .unwrap()
                .push((key.clone(), r.argv().to_vec()));
            let mut m = self.0.routes.lock().unwrap();
            let reply = match m.get_mut(&key) {
                Some(q) if q.len() > 1 => q.pop_front(),
                Some(q) => q.front().cloned(),
                None => None,
            };
            let stdout = match reply {
                Some(r) => r,
                // an unscripted read: the endpoint does not exist
                None if r.shape() == "gh_api_get" => "HTTP/2.0 404 Not Found\r\n\r\n{}".into(),
                None => return Err(RunnerError::Io(format!("unscripted {key}"))),
            };
            let code = i32::from(!stdout.starts_with("HTTP/2.0 200"));
            Ok(Output {
                code,
                stdout,
                stderr: String::new(),
            })
        }
    }

    fn ok(body: &str) -> String {
        format!("HTTP/2.0 200 OK\r\nEtag: \"e1\"\r\n\r\n{body}")
    }
    fn iso(t: i64) -> String {
        time::OffsetDateTime::from_unix_timestamp(t)
            .unwrap()
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap()
    }
    fn commit(subject: &str, id: Option<&str>, t: i64) -> Value {
        let trailer = id.map_or(String::new(), |i| {
            format!("\n\nClaude-Session: https://claude.ai/code/{i}")
        });
        json!({"commit": {"message": format!("{subject}{trailer}"), "committer": {"date": iso(t)}}})
    }
    fn commits(v: &[Value]) -> String {
        ok(&json!(v).to_string())
    }
    fn events(pushes: &[(&str, &str)]) -> String {
        let v: Vec<_> = pushes
            .iter()
            .map(|(r, b)| json!({"type":"PushEvent","repo":{"name":r},"payload":{"ref":format!("refs/heads/{b}")}}))
            .collect();
        ok(&json!(v).to_string())
    }
    fn refs(list: &[(&str, &str)]) -> String {
        let v: Vec<_> = list
            .iter()
            .map(|(b, s)| json!({"ref": format!("refs/heads/{b}"), "object": {"sha": s}}))
            .collect();
        ok(&json!(v).to_string())
    }

    /// The phone case: login, one pushed branch in acme/api, `commits` for it.
    fn phone(f: &Fake, list: &[Value]) {
        f.on(USER, &ok(r#"{"login":"octo"}"#))
            .on(EVENTS, &events(&[("acme/api", "claude/x")]))
            .on(EVENTS, NM)
            .on(REFS, &refs(&[("claude/x", "s1")]))
            .on(REFS, NM)
            .on(X, &commits(list));
    }

    fn src(f: &Arc<Fake>, db: &Db, clock: &Arc<AtomicI64>) -> CloudDiscoverySource<Fx> {
        let runner = Arc::new(Runner::new(
            Fx(f.clone()),
            RunnerPolicy::read_only(),
            Redactor::default(),
        ));
        let clock = clock.clone();
        CloudDiscoverySource::new(
            "cloud".into(),
            runner,
            db.clone(),
            Arc::new(move || clock.load(Ordering::SeqCst)),
        )
    }
    fn setup() -> (Arc<Fake>, Db, Arc<AtomicI64>) {
        (
            Arc::new(Fake::default()),
            Db::open_in_memory().unwrap(),
            Arc::new(AtomicI64::new(NOW)),
        )
    }
    fn kinds(evs: &[NewEvent]) -> Vec<&str> {
        evs.iter().map(|e| e.kind.as_str()).collect()
    }
    fn rows(db: &Db) -> Vec<SessionRow> {
        db.list_sessions(SessionFilter {
            include_archived: true,
            ..SessionFilter::default()
        })
        .unwrap()
    }
    fn known(db: &Db, csid: Option<&str>, state: &str, work_dir: Option<&Path>) -> SessionRow {
        let r = row_of(csid, state, work_dir);
        db.insert_session(&r).unwrap();
        r
    }
    fn row_of(csid: Option<&str>, state: &str, work_dir: Option<&Path>) -> SessionRow {
        SessionRow {
            id: SessionId::new(),
            parent_id: None,
            env_id: "default".into(),
            repo: Some("acme/api".into()),
            title: "started here".into(),
            status: SessionStatus::Exited,
            state: state.into(),
            light: Light::Green,
            pid: None,
            cloud_session_id: csid.map(Into::into),
            prompt_sha: "abc123".into(),
            created_at: 1,
            updated_at: 1,
            archived_at: None,
            profile: "default".into(),
            location: "cloud".into(),
            work_dir: work_dir.map(|p| p.display().to_string()),
            agent: "claude".into(),
        }
    }

    fn phone_base(f: &Fake) {
        f.on(USER, &ok(r#"{"login":"octo"}"#))
            .on(EVENTS, &events(&[("acme/api", "claude/x")]))
            .on(EVENTS, NM)
            .on(REFS, &refs(&[("claude/x", "s1")]))
            .on(REFS, NM)
            .on(REPO, &ok(r#"{"default_branch":"main"}"#));
    }

    #[tokio::test]
    async fn compare_keeps_base_branch_sessions_out_of_the_group() {
        let (f, db, clock) = setup();
        phone_base(&f);
        f.on(
            CMP,
            &ok(&json!({"ahead_by":1,"commits":[commit("own", Some(A), NOW - 60)]}).to_string()),
        );
        // the plain commits reply would have added a merged session of the base branch
        f.on(
            X,
            &commits(&[
                commit("own", Some(A), NOW - 60),
                commit("merged", Some(B), NOW - 9000),
            ]),
        );
        let s = src(&f, &db, &clock);
        s.poll().await.unwrap();
        assert_eq!(f.count(X), 0);
        assert_eq!(f.count(REPO), 1);
        let all = rows(&db);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].cloud_session_id.as_deref(), Some(A));
        // nothing ahead: no sessions, the row stays
        assert!(s.poll().await.unwrap().is_empty());
        assert_eq!(rows(&db).len(), 1);
    }

    #[tokio::test]
    async fn a_long_branch_reads_the_last_pages_of_the_compare() {
        let (f, db, clock) = setup();
        phone_base(&f);
        let old: Vec<_> = (0..50)
            .map(|i| commit("old", Some(B), NOW - 900_000 + i))
            .collect();
        let p2: Vec<_> = (0..50)
            .map(|i| commit("mid", Some(B), NOW - 90_000 + i))
            .collect();
        let p3: Vec<_> = (0..20)
            .map(|i| commit("new", Some(A), NOW - 600 + i))
            .collect();
        let page = |c: &[Value]| ok(&json!({"total_commits":120,"commits":c}).to_string());
        f.on(CMP, &page(&old));
        f.on(&format!("{CMP}&page=3"), &page(&p3));
        f.on(&format!("{CMP}&page=2"), &page(&p2));
        let s = src(&f, &db, &clock);
        s.poll().await.unwrap();
        assert_eq!(f.count(&format!("{CMP}&page=3")), 1);
        assert_eq!(f.count(&format!("{CMP}&page=2")), 1);
        assert_eq!(f.count(X), 0);
        assert!(
            rows(&db)
                .iter()
                .any(|r| r.cloud_session_id.as_deref() == Some(A))
        );
    }

    #[tokio::test]
    async fn a_branch_of_exactly_one_page_is_one_call() {
        let (f, db, clock) = setup();
        phone_base(&f);
        let c: Vec<_> = (0..50)
            .map(|i| commit("c", Some(A), NOW - 600 + i))
            .collect();
        f.on(
            CMP,
            &ok(&json!({"total_commits":50,"commits":c}).to_string()),
        );
        src(&f, &db, &clock).poll().await.unwrap();
        assert_eq!(f.keys().iter().filter(|k| k.contains("compare")).count(), 1);
        assert_eq!(rows(&db).len(), 1);
    }

    #[tokio::test]
    async fn compare_with_nothing_ahead_finds_no_session() {
        let (f, db, clock) = setup();
        phone_base(&f);
        f.on(CMP, &ok(r#"{"ahead_by":0,"commits":[]}"#));
        let s = src(&f, &db, &clock);
        assert!(s.poll().await.unwrap().is_empty());
        assert!(rows(&db).is_empty());
        assert_eq!(f.count(X), 0);
    }

    #[tokio::test]
    async fn unknown_default_branch_or_missing_compare_falls_back_to_commits() {
        // repos/{r} is 404 (unscripted)
        let (f, db, clock) = setup();
        phone(&f, &[commit("a", Some(A), NOW - 60)]);
        src(&f, &db, &clock).poll().await.unwrap();
        assert_eq!((f.count(REPO), f.count(X)), (1, 1));
        assert_eq!(rows(&db).len(), 1);
        // compare is 404 (unscripted)
        let (f, db, clock) = setup();
        phone(&f, &[commit("a", Some(A), NOW - 60)]);
        f.on(REPO, &ok(r#"{"default_branch":"main"}"#));
        src(&f, &db, &clock).poll().await.unwrap();
        assert_eq!((f.count(CMP), f.count(X)), (1, 1));
        assert_eq!(rows(&db).len(), 1);
    }

    #[tokio::test]
    async fn a_superseded_session_is_stale_whatever_its_age() {
        let (f, db, clock) = setup();
        phone(
            &f,
            &[
                commit("newer", Some(B), NOW - 3600),
                commit("older", Some(A), NOW - 3700),
            ],
        );
        let s = src(&f, &db, &clock);
        let evs = s.poll().await.unwrap();
        let state_of = |csid: &str| {
            rows(&db)
                .into_iter()
                .find(|r| r.cloud_session_id.as_deref() == Some(csid))
                .unwrap()
                .state
        };
        assert_eq!(state_of(B), "cloud_quiet");
        assert_eq!(state_of(A), "cloud_stale");
        assert!(evs.iter().any(|e| e.data["state"] == "cloud_stale"));
    }

    #[tokio::test]
    async fn a_profile_the_api_serves_is_not_adopted_and_keeps_its_api_state() {
        let (f, db, clock) = setup();
        phone(
            &f,
            &[
                commit("known work", Some(A), NOW - 60),
                commit("unknown work", Some(B), NOW - 120),
            ],
        );
        // A has a row with a state from the service; B has none
        let a = known(&db, Some(A), "cloud_idle", None);
        let s = src(&f, &db, &clock);
        s.api_served.lock().unwrap().insert("default".into());
        let evs = s.poll().await.unwrap();
        assert!(evs.is_empty(), "{evs:?}");
        assert_eq!(rows(&db).len(), 1);
        assert_eq!(db.get_session(&a.id).unwrap().state, "cloud_idle");
    }

    #[tokio::test]
    async fn phone_session_in_an_unconfigured_repo_is_discovered_through_the_event_feed() {
        let (f, db, clock) = setup();
        phone(
            &f,
            &[
                commit("add the thing", Some(A), NOW - 60),
                commit("start", Some(A), NOW - 600),
            ],
        );
        let s = src(&f, &db, &clock);
        let evs = s.poll().await.unwrap();
        assert_eq!(
            kinds(&evs),
            ["session.discovered", "session.cloud_activity"]
        );
        assert_eq!(
            evs[0].data,
            json!({"repo":"acme/api","branch":"claude/x","url":format!("https://claude.ai/code/{A}")})
        );
        assert_eq!(
            evs[1].data,
            json!({"branch":"claude/x","last_commit_at":NOW-60,"commits":2,"state":"cloud_active"})
        );
        let all = rows(&db);
        assert_eq!(all.len(), 1);
        let r = &all[0];
        assert_eq!(evs[0].session_id, r.id);
        assert_eq!(r.cloud_session_id.as_deref(), Some(A));
        assert_eq!(r.title, "add the thing");
        assert_eq!(
            (r.status, r.state.as_str(), r.light, r.location.as_str()),
            (SessionStatus::Exited, "cloud_active", Light::Green, "cloud")
        );
        assert_eq!(r.repo.as_deref(), Some("acme/api"));
        assert_eq!((r.parent_id.clone(), r.work_dir.clone()), (None, None));
        assert_eq!(
            (r.agent.as_str(), r.profile.as_str()),
            ("claude", "default")
        );
        assert_eq!((r.created_at, r.updated_at), (NOW - 600, NOW - 60));
        assert!(cd::is_adopted(&r.prompt_sha));
        // 304 everywhere: nothing new, no commits read again, no second row
        assert!(s.poll().await.unwrap().is_empty());
        assert_eq!(f.count(X), 1);
        assert_eq!(f.count(REFS), 2);
        assert_eq!(rows(&db).len(), 1);
        // the conditional headers were sent
        let calls = f.calls.lock().unwrap();
        let last = calls.iter().rfind(|c| c.0 == REFS).unwrap();
        assert!(
            last.1.contains(&"If-None-Match: \"e1\"".to_string()),
            "{:?}",
            last.1
        );
    }

    #[tokio::test]
    async fn sessions_on_one_branch_are_grouped_under_the_oldest() {
        let (f, db, clock) = setup();
        phone(
            &f,
            &[
                commit("c3", Some(C), NOW - 100),
                commit("b1", Some(B), NOW - 2000),
                commit("a2", Some(A), NOW - 3000),
                commit("a1", Some(A), NOW - 9000),
            ],
        );
        let s = src(&f, &db, &clock);
        let evs = s.poll().await.unwrap();
        assert_eq!(
            evs.iter()
                .filter(|e| e.kind == "session.discovered")
                .count(),
            3
        );
        let by = |id: &str| {
            rows(&db)
                .into_iter()
                .find(|r| r.cloud_session_id.as_deref() == Some(id))
                .unwrap()
        };
        let (a, b, c) = (by(A), by(B), by(C));
        assert_eq!(a.parent_id, None);
        assert_eq!(b.parent_id, Some(a.id.clone()));
        assert_eq!(c.parent_id, Some(a.id.clone()));
        // the root is announced first
        assert_eq!(evs[0].session_id, a.id);
    }

    #[tokio::test]
    async fn a_session_neil_knows_is_the_root_and_gets_no_second_row() {
        let (f, db, clock) = setup();
        // started by Neil, id stored under its other spelling
        let mine = known(&db, Some("cse_01QqRrSsTtUuVvWw"), "in_cloud", None);
        phone(
            &f,
            &[
                commit("c", Some(C), NOW - 60),
                commit("a", Some(A), NOW - 5000),
            ],
        );
        let s = src(&f, &db, &clock);
        let evs = s.poll().await.unwrap();
        assert_eq!(rows(&db).len(), 2, "one adopted, none for the known one");
        let adopted = rows(&db).into_iter().find(|r| r.id != mine.id).unwrap();
        assert_eq!(adopted.cloud_session_id.as_deref(), Some(A));
        assert_eq!(
            adopted.parent_id,
            Some(mine.id.clone()),
            "known session wins the root"
        );
        // the known one gets activity, never `discovered`
        let ours: Vec<_> = evs.iter().filter(|e| e.session_id == mine.id).collect();
        assert_eq!(
            kinds(&ours.iter().map(|e| (*e).clone()).collect::<Vec<_>>()),
            ["session.cloud_activity"]
        );
        assert_eq!(ours[0].data["state"], "cloud_active");
    }

    #[tokio::test]
    async fn archived_rows_are_never_adopted_again_and_get_nothing() {
        let (f, db, clock) = setup();
        let old = known(&db, Some(A), "in_cloud", None);
        db.archive(&old.id, 5).unwrap();
        phone(&f, &[commit("a", Some(A), NOW - 60)]);
        let s = src(&f, &db, &clock);
        assert!(s.poll().await.unwrap().is_empty());
        assert_eq!(rows(&db).len(), 1);
    }

    #[tokio::test]
    async fn pr_and_done_states_are_not_overridden_by_activity() {
        let (f, db, clock) = setup();
        known(&db, Some(A), "cloud_pr", None);
        known(&db, Some(B), "cloud_done", None);
        phone(
            &f,
            &[
                commit("a", Some(A), NOW - 60),
                commit("b", Some(B), NOW - 70),
            ],
        );
        let s = src(&f, &db, &clock);
        assert!(s.poll().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_branch_without_trailers_is_one_pseudo_session() {
        let (f, db, clock) = setup();
        phone(
            &f,
            &[
                commit("two", None, NOW - 60),
                commit("one", None, NOW - 600),
            ],
        );
        let s = src(&f, &db, &clock);
        let evs = s.poll().await.unwrap();
        assert_eq!(
            kinds(&evs),
            ["session.discovered", "session.cloud_activity"]
        );
        assert_eq!(
            evs[0].data["url"],
            "https://github.com/acme/api/tree/claude/x"
        );
        let all = rows(&db);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].cloud_session_id, None);
        assert_eq!(all[0].prompt_sha, "branch:acme/api#claude/x");
        // a restart (fresh state) finds the same row
        let again = src(&f, &db, &clock);
        assert!(again.poll().await.unwrap().is_empty());
        assert_eq!(rows(&db).len(), 1);
    }

    #[tokio::test]
    async fn invalid_trailer_ids_are_ignored() {
        let (f, db, clock) = setup();
        let bad = |id: &str, t: i64| commit("x", Some(id), t);
        phone(
            &f,
            &[
                bad("session_x", NOW - 10),
                bad("../../etc", NOW - 20),
                commit("ok", Some(A), NOW - 30),
            ],
        );
        let s = src(&f, &db, &clock);
        s.poll().await.unwrap();
        let all = rows(&db);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].cloud_session_id.as_deref(), Some(A));
    }

    #[tokio::test]
    async fn activity_moves_on_with_time_without_new_calls() {
        let (f, db, clock) = setup();
        phone(&f, &[commit("a", Some(A), NOW - 60)]);
        let s = src(&f, &db, &clock);
        let evs = s.poll().await.unwrap();
        assert_eq!(evs[1].data["state"], "cloud_active");
        clock.store(NOW + 1000, Ordering::SeqCst);
        let evs = s.poll().await.unwrap();
        assert_eq!(kinds(&evs), ["session.cloud_activity"]);
        assert_eq!(evs[0].data["state"], "cloud_quiet");
        assert!(s.poll().await.unwrap().is_empty(), "only on change");
        clock.store(NOW + 90_000, Ordering::SeqCst);
        let evs = s.poll().await.unwrap();
        assert_eq!(evs[0].data["state"], "cloud_stale");
        assert_eq!(f.count(X), 1);
    }

    #[tokio::test]
    async fn a_new_commit_is_read_and_reported() {
        let (f, db, clock) = setup();
        f.on(USER, &ok(r#"{"login":"octo"}"#))
            .on(EVENTS, &events(&[("acme/api", "claude/x")]))
            .on(EVENTS, NM)
            .on(REFS, &refs(&[("claude/x", "s1")]))
            .on(REFS, &refs(&[("claude/x", "s2")]))
            .on(X, &commits(&[commit("one", Some(A), NOW - 60)]))
            .on(
                X,
                &commits(&[
                    commit("two", Some(A), NOW - 5),
                    commit("one", Some(A), NOW - 60),
                ]),
            );
        let s = src(&f, &db, &clock);
        s.poll().await.unwrap();
        clock.store(NOW + 10, Ordering::SeqCst);
        let evs = s.poll().await.unwrap();
        assert_eq!(kinds(&evs), ["session.cloud_activity"]);
        assert_eq!(evs[0].data["commits"], 2);
        assert_eq!(f.count(X), 2);
    }

    #[tokio::test]
    async fn a_branch_that_disappears_is_done() {
        let (f, db, clock) = setup();
        f.on(USER, &ok(r#"{"login":"octo"}"#))
            .on(EVENTS, &events(&[("acme/api", "claude/x")]))
            .on(REFS, &refs(&[("claude/x", "s1")]))
            .on(REFS, &refs(&[]))
            .on(X, &commits(&[commit("a", Some(A), NOW - 60)]));
        let s = src(&f, &db, &clock);
        s.poll().await.unwrap();
        let evs = s.poll().await.unwrap();
        assert_eq!(kinds(&evs), ["session.cloud_activity"]);
        assert_eq!(evs[0].data["state"], "cloud_done");
        assert!(s.poll().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn rate_limit_backs_off_and_doubles() {
        let (f, db, clock) = setup();
        f.on(USER, "HTTP/2.0 403 Forbidden\r\n\r\n{}");
        let s = src(&f, &db, &clock);
        assert!(s.poll().await.is_err());
        assert_eq!(f.count(USER), 1);
        clock.store(NOW + 59, Ordering::SeqCst);
        assert!(s.poll().await.unwrap().is_empty());
        assert_eq!(f.count(USER), 1, "waiting");
        clock.store(NOW + 61, Ordering::SeqCst);
        assert!(s.poll().await.is_err());
        assert_eq!(f.count(USER), 2);
        clock.store(NOW + 61 + 119, Ordering::SeqCst);
        s.poll().await.unwrap();
        assert_eq!(f.count(USER), 2, "second wait is 120 s");
        // recovers
        f.on(USER, &ok(r#"{"login":"octo"}"#))
            .on(USER, &ok(r#"{"login":"octo"}"#));
        f.routes.lock().unwrap().get_mut(USER).unwrap().pop_front();
        phone(&f, &[commit("a", Some(A), NOW - 60)]);
        clock.store(NOW + 61 + 121, Ordering::SeqCst);
        s.poll().await.unwrap();
        assert_eq!(rows(&db).len(), 1);
    }

    #[tokio::test]
    async fn shared_repo_adopts_only_branches_the_user_pushed() {
        let (f, db, clock) = setup();
        f.on(USER, &ok(r#"{"login":"octo"}"#))
            .on(EVENTS, &events(&[("acme/api", "claude/mine")]))
            .on(REFS, &refs(&[("claude/mine", "s1"), ("claude/x", "s2")]))
            .on(
                "repos/acme/api/commits?sha=claude/mine&per_page=50",
                &commits(&[commit("m", Some(A), NOW - 60)]),
            )
            .on(X, &commits(&[commit("theirs", Some(B), NOW - 60)]));
        let s = src(&f, &db, &clock);
        s.poll().await.unwrap();
        let all = rows(&db);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].cloud_session_id.as_deref(), Some(A));
    }

    #[tokio::test]
    async fn configured_repo_needs_no_event_feed() {
        let (f, db, clock) = setup();
        f.on(USER, &ok(r#"{"login":"octo"}"#))
            .on(ACT, &pushed_by("octo", "claude/x"))
            .on(REFS, &refs(&[("claude/x", "s1")]))
            .on(X, &commits(&[commit("a", Some(A), NOW - 60)]));
        let mut s = src(&f, &db, &clock);
        s.repos = vec!["acme/api".into()];
        s.scan_account = false;
        s.poll().await.unwrap();
        assert_eq!(rows(&db).len(), 1);
        assert!(f.keys().iter().all(|k| !k.starts_with("users/")));
    }

    const BAD_REFS: &str = "repos/acme/bad/git/matching-refs/heads/claude";
    const E500: &str = "HTTP/2.0 500 Internal Server Error\r\n\r\n{}";

    /// Improve 8.3: one repository that cannot be read is skipped, the others are read.
    #[tokio::test]
    async fn one_failing_repo_does_not_abort_the_poll() {
        let (f, db, clock) = setup();
        f.on(USER, &ok(r#"{"login":"octo"}"#))
            .on(BAD_REFS, E500)
            .on(BAD_REFS, &refs(&[]))
            .on(ACT, &pushed_by("octo", "claude/x"))
            .on(REFS, &refs(&[("claude/x", "s1")]))
            .on(X, &commits(&[commit("a", Some(A), NOW - 60)]));
        let mut s = src(&f, &db, &clock);
        s.repos = vec!["acme/bad".into(), "acme/api".into()];
        s.scan_account = false;
        let evs = s.poll().await.expect("the poll goes on");
        assert!(kinds(&evs).contains(&"session.discovered"));
        assert_eq!(rows(&db).len(), 1);
        assert!(s.st().backoff.is_none());
        assert!(s.st().repo_errors["acme/bad"].contains("HTTP 500"));
        // it is tried again on the next poll, and forgotten once it answers
        s.poll().await.unwrap();
        assert!(s.st().repo_errors.is_empty());
    }

    /// Two repositories in a row failing is not one bad repository: back off.
    #[tokio::test]
    async fn every_repo_failing_backs_off() {
        let (f, db, clock) = setup();
        f.on(USER, &ok(r#"{"login":"octo"}"#))
            .on(BAD_REFS, E500)
            .on(REFS, E500);
        let mut s = src(&f, &db, &clock);
        s.repos = vec!["acme/bad".into(), "acme/api".into()];
        s.scan_account = false;
        let e = s.poll().await.unwrap_err().to_string();
        assert!(e.contains("HTTP 500") && e.contains("retry in 60 s"), "{e}");
    }

    /// Improve 8.3: the wait GitHub asks for is the wait.
    #[tokio::test]
    async fn retry_after_is_honoured() {
        let (f, db, clock) = setup();
        f.on(USER, &ok(r#"{"login":"octo"}"#))
            .on(
                BAD_REFS,
                "HTTP/2.0 429 Too Many Requests\r\nRetry-After: 900\r\n\r\n{}",
            )
            // the primary limit: remaining 0 and a reset time
            .on(
                BAD_REFS,
                &format!(
                    "HTTP/2.0 403 Forbidden\r\nX-RateLimit-Remaining: 0\r\nX-RateLimit-Reset: {}\r\n\r\n{{}}",
                    NOW + 900 + 1200
                ),
            )
            // an absurd value is capped
            .on(
                BAD_REFS,
                "HTTP/2.0 429 Too Many Requests\r\nRetry-After: 999999\r\n\r\n{}",
            );
        let mut s = src(&f, &db, &clock);
        s.repos = vec!["acme/bad".into(), "acme/api".into()];
        s.scan_account = false;
        let e = s.poll().await.unwrap_err().to_string();
        assert!(e.contains("retry in 900 s"), "{e}");
        assert_eq!(f.count(REFS), 0, "a rate limit stops the poll at once");
        let calls = f.keys().len();
        clock.store(NOW + 899, Ordering::SeqCst);
        assert!(s.poll().await.unwrap().is_empty());
        assert_eq!(f.keys().len(), calls, "no call before the time is up");
        clock.store(NOW + 900, Ordering::SeqCst);
        let e = s.poll().await.unwrap_err().to_string();
        assert!(e.contains("retry in 1200 s"), "{e}");
        clock.store(NOW + 2100, Ordering::SeqCst);
        let e = s.poll().await.unwrap_err().to_string();
        assert!(e.contains("retry in 3600 s"), "{e}");
    }

    /// A push of `branch` by `login` in a `repos/<r>/activity` reply.
    fn pushed_by(login: &str, branch: &str) -> String {
        ok(
            &json!([{"ref": format!("refs/heads/{branch}"), "activity_type": "push",
                    "timestamp": iso(NOW - 90), "actor": {"login": login}}])
            .to_string(),
        )
    }

    #[tokio::test]
    async fn configured_repo_adopts_only_the_users_own_pushes() {
        let (f, db, clock) = setup();
        // a shared repository from `source.repos` / `[[repos]]` / a profile's `repos`:
        // claude/x is a colleague's branch, claude/mine is the user's
        f.on(USER, &ok(r#"{"login":"octo"}"#))
            .on(ACT, &pushed_by("octo", "claude/mine"))
            .on(REFS, &refs(&[("claude/mine", "s1"), ("claude/x", "s2")]))
            .on(
                "repos/acme/api/commits?sha=claude/mine&per_page=50",
                &commits(&[commit("m", Some(A), NOW - 60)]),
            )
            .on(X, &commits(&[commit("theirs", Some(B), NOW - 60)]));
        let mut s = src(&f, &db, &clock);
        s.repos = vec!["acme/api".into()];
        s.scan_account = false;
        let evs = s.poll().await.unwrap();
        let all = rows(&db);
        assert_eq!(all.len(), 1, "{evs:?}");
        assert_eq!(all[0].cloud_session_id.as_deref(), Some(A));
        assert!(evs.iter().all(|e| e.session_id == all[0].id));
        // nothing but reads went out
        assert!(
            f.calls
                .lock()
                .unwrap()
                .iter()
                .all(|(k, _)| k != "gh_api_delete")
        );
    }

    #[tokio::test]
    async fn configured_repo_without_ownership_info_adopts_nothing_but_follows_known_rows() {
        let (f, db, clock) = setup();
        // the activity API is refused (403) and the event feed is off: nobody's branch is
        // known to be the user's
        f.on(USER, &ok(r#"{"login":"octo"}"#))
            .on(ACT, "HTTP/2.0 403 Forbidden\r\n\r\n{}")
            .on(REFS, &refs(&[("claude/x", "s1")]))
            .on(
                X,
                &commits(&[
                    commit("theirs", Some(B), NOW - 60),
                    commit("mine", Some(A), NOW - 120),
                ]),
            );
        // A is a session Neil started; B is somebody's
        let mine = known(&db, Some(A), "in_cloud", None);
        let mut s = src(&f, &db, &clock);
        s.repos = vec!["acme/api".into()];
        s.scan_account = false;
        let evs = s.poll().await.unwrap();
        assert!(
            evs.iter()
                .any(|e| e.session_id == mine.id && e.kind == "session.cloud_activity")
        );
        // B shares the branch of a session Neil follows, so it is taken as the user's
        // (existing rule for a branch Neil already follows)
        assert_eq!(rows(&db).len(), 2);

        // the same repository with no known row: nothing is adopted
        let (f, db, clock) = setup();
        f.on(USER, &ok(r#"{"login":"octo"}"#))
            .on(ACT, "HTTP/2.0 403 Forbidden\r\n\r\n{}")
            .on(REFS, &refs(&[("claude/x", "s1")]))
            .on(X, &commits(&[commit("theirs", Some(B), NOW - 60)]));
        let mut s = src(&f, &db, &clock);
        s.repos = vec!["acme/api".into()];
        s.scan_account = false;
        assert!(s.poll().await.unwrap().is_empty());
        assert!(rows(&db).is_empty());
    }

    #[tokio::test]
    async fn old_sessions_are_not_adopted() {
        let (f, db, clock) = setup();
        let old = NOW - 31 * 24 * 3600;
        phone(&f, &[commit("a", Some(A), old)]);
        let s = src(&f, &db, &clock);
        assert!(s.poll().await.unwrap().is_empty());
        assert!(rows(&db).is_empty());
    }

    #[tokio::test]
    async fn at_most_ten_commit_reads_per_tick() {
        let (f, db, clock) = setup();
        let names: Vec<String> = (0..12).map(|i| format!("claude/b{i:02}")).collect();
        let list: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "s")).collect();
        let mine: Vec<Value> = names
            .iter()
            .map(|n| {
                json!({"ref": format!("refs/heads/{n}"), "activity_type": "push",
                       "timestamp": iso(NOW - 90), "actor": {"login": "octo"}})
            })
            .collect();
        f.on(USER, &ok(r#"{"login":"octo"}"#))
            .on(ACT, &ok(&json!(mine).to_string()))
            .on(REFS, &refs(&list));
        for n in &names {
            f.on(
                &format!("repos/acme/api/commits?sha={n}&per_page=50"),
                &commits(&[commit("c", None, NOW - 60)]),
            );
        }
        let mut s = src(&f, &db, &clock);
        s.repos = vec!["acme/api".into()];
        s.scan_account = false;
        s.poll().await.unwrap();
        let reads = |f: &Fake| f.keys().iter().filter(|k| k.contains("/commits?")).count();
        assert_eq!(reads(&f), 10);
        s.poll().await.unwrap();
        assert_eq!(reads(&f), 12);
        assert_eq!(rows(&db).len(), 12);
    }

    #[tokio::test]
    async fn leftover_status_branches_are_not_sessions_and_deleted_once_with_a_checkout() {
        let t = tempfile::tempdir().unwrap();
        let (f, db, clock) = setup();
        known(&db, Some(A), "done", Some(t.path()));
        f.on(REFS, &refs(&[("claude/neil-status/01AbCdEfGhIjKlMn", "s")]))
            .on("gh_api_delete_status", "");
        let mut s = src(&f, &db, &clock);
        s.repos = vec!["acme/api".into()];
        s.scan_account = false;
        s.poll().await.unwrap();
        s.poll().await.unwrap();
        assert_eq!(f.count("gh_api_delete_status"), 1);
        assert!(f.keys().iter().all(|k| !k.contains("/commits?")));
        assert_eq!(rows(&db).len(), 1);
        let calls = f.calls.lock().unwrap();
        let del = calls
            .iter()
            .find(|c| c.0 == "gh_api_delete_status")
            .unwrap();
        assert_eq!(
            del.1.last().unwrap(),
            "repos/acme/api/git/refs/heads/claude/neil-status/01AbCdEfGhIjKlMn"
        );
    }

    /// A status ref in a shared repository is deleted only when its id is a session row of
    /// a profile this source serves: other people's refs (and other profiles') stay.
    #[tokio::test]
    async fn foreign_status_ref_is_never_deleted() {
        let t = tempfile::tempdir().unwrap();
        let (f, db, clock) = setup();
        // a checkout of the repository is known, but no row has the ref's id
        known(&db, None, "done", Some(t.path()));
        // a row of a profile this source does not serve
        let mut other = row_of(Some(B), "done", Some(t.path()));
        other.profile = "work".into();
        db.insert_session(&other).unwrap();
        // a local row that happens to carry the id
        let mut local = row_of(Some("session_01LoCaLxxxxxxxxx"), "done", Some(t.path()));
        local.location = "local".into();
        db.insert_session(&local).unwrap();
        f.on(
            REFS,
            &refs(&[
                ("claude/neil-status/01UnKnOwNxxxxxxx", "s"),
                ("claude/neil-status/01ZzYyXxWwVvUuTt", "s"),
                ("claude/neil-status/01LoCaLxxxxxxxxx", "s"),
            ]),
        )
        .on("gh_api_delete_status", "");
        let mut s = src(&f, &db, &clock);
        s.repos = vec!["acme/api".into()];
        s.scan_account = false;
        s.poll().await.unwrap();
        s.poll().await.unwrap();
        assert_eq!(f.count("gh_api_delete_status"), 0);
    }

    #[tokio::test]
    async fn leftover_status_branches_without_a_checkout_are_ignored() {
        let (f, db, clock) = setup();
        f.on(REFS, &refs(&[("claude/neil-status/01AbCdEfGhIj", "s")]));
        let mut s = src(&f, &db, &clock);
        s.repos = vec!["acme/api".into()];
        s.scan_account = false;
        s.poll().await.unwrap();
        assert_eq!(f.count("gh_api_delete_status"), 0);
        assert!(rows(&db).is_empty());
    }

    const IA: &str = "01AbCdEfGhIjKlMn";
    const IB: &str = "01ZzYyXxWwVvUuTt";
    const IU: &str = "01UnKnOwNxxxxxxx";
    fn sref(id: &str) -> String {
        format!("claude/neil-status/{id}")
    }
    fn sfile(id: &str) -> String {
        format!("repos/acme/api/contents/status.json?ref=claude/neil-status/{id}")
    }
    fn status_json(state: &str, kids: &[&str]) -> String {
        let k: Vec<String> = kids.iter().map(|k| format!("\"{k}\"")).collect();
        ok(&format!(
            r#"{{"children":[{}],"state":"{state}","subagents":[{{"id":"a1","state":"running","type":"Explore"}}],"v":1}}"#,
            k.join(",")
        ))
    }
    fn on_status(f: &Fake, list: &[(&str, &str)]) {
        let sr: Vec<(String, &str)> = list.iter().map(|(i, s)| (sref(i), *s)).collect();
        let r: Vec<(&str, &str)> = sr.iter().map(|(b, s)| (b.as_str(), *s)).collect();
        f.on(REFS, &refs(&r));
    }
    fn status_src(f: &Arc<Fake>, db: &Db, clock: &Arc<AtomicI64>) -> CloudDiscoverySource<Fx> {
        let mut s = src(f, db, clock);
        s.repos = vec!["acme/api".into()];
        s.scan_account = false;
        s.status_ref = true;
        s
    }

    #[tokio::test]
    async fn status_refs_are_ignored_when_off() {
        let (f, db, clock) = setup();
        known(&db, Some(A), "cloud_quiet", None);
        on_status(&f, &[(IA, "s1")]);
        let mut s = status_src(&f, &db, &clock);
        s.status_ref = false;
        assert!(s.poll().await.unwrap().is_empty());
        assert_eq!(f.count(&sfile(IA)), 0);
        assert_eq!(f.count("gh_api_delete_status"), 0);
    }

    #[tokio::test]
    async fn status_sets_state_children_subagents_and_a_commitless_child_row() {
        let (f, db, clock) = setup();
        let a = known(&db, Some(A), "cloud_quiet", None);
        on_status(&f, &[(IA, "s1"), (IB, "s2")]);
        f.on(&sfile(IA), &status_json("busy", &[IB]))
            .on(&sfile(IB), &status_json("idle", &[]));
        let s = status_src(&f, &db, &clock);
        let evs = s.poll().await.unwrap();
        let st: Vec<_> = evs
            .iter()
            .filter(|e| e.kind == "session.cloud_status" && e.session_id == a.id)
            .collect();
        assert_eq!(st.len(), 1, "{:?}", kinds(&evs));
        assert_eq!(st[0].data["state"], "cloud_busy");
        assert_eq!(st[0].data["children"], json!([IB]));
        assert_eq!(
            st[0].data["subagents"],
            json!([{"id":"a1","state":"running","type":"Explore"}])
        );
        // the child had a status ref but no commit: a discovered row under the true parent
        let all = rows(&db);
        let kid = all.iter().find(|r| r.id != a.id).unwrap();
        assert_eq!(kid.parent_id.as_ref(), Some(&a.id));
        assert_eq!(kid.cloud_session_id.as_deref(), Some(B));
        assert_eq!(kid.state, "discovered");
        assert!(
            evs.iter()
                .any(|e| e.kind == "session.discovered" && e.session_id == kid.id)
        );
        // unchanged sha: nothing again, no second read
        assert!(
            s.poll()
                .await
                .unwrap()
                .iter()
                .all(|e| e.kind != "session.cloud_status" || e.session_id != a.id)
        );
        assert_eq!(f.count(&sfile(IA)), 1);
    }

    #[tokio::test]
    async fn status_links_an_existing_child_row_and_never_makes_a_cycle() {
        let (f, db, clock) = setup();
        let a = known(&db, Some(A), "cloud_quiet", None);
        let b = known(&db, Some(B), "cloud_quiet", None);
        on_status(&f, &[(IA, "s1"), (IB, "s2")]);
        f.on(&sfile(IA), &status_json("idle", &[IB]))
            .on(&sfile(IB), &status_json("idle", &[IA]));
        let s = status_src(&f, &db, &clock);
        s.poll().await.unwrap();
        assert_eq!(
            db.get_session(&b.id).unwrap().parent_id.as_ref(),
            Some(&a.id)
        );
        assert_eq!(db.get_session(&a.id).unwrap().parent_id, None);
    }

    #[tokio::test]
    async fn status_never_overwrites_cloud_pr_and_beats_commit_time_states() {
        let (f, db, clock) = setup();
        let a = known(&db, Some(A), "cloud_pr", None);
        on_status(&f, &[(IA, "s1")]);
        f.on(&sfile(IA), &status_json("busy", &[]));
        let s = status_src(&f, &db, &clock);
        let evs = s.poll().await.unwrap();
        let st = evs.iter().find(|e| e.kind == "session.cloud_status");
        assert!(st.is_none_or(|e| e.data["state"] == "cloud_pr"), "{evs:?}");
        assert_eq!(db.get_session(&a.id).unwrap().state, "cloud_pr");

        // a busy session: commits do not turn it into cloud_active
        let (f, db, clock) = setup();
        known(&db, Some(A), "cloud_busy", None);
        f.on(REFS, &refs(&[("claude/x", "s1"), (&sref(IA), "s9")]))
            .on(X, &commits(&[commit("c", Some(A), NOW - 10)]))
            .on(&sfile(IA), &status_json("busy", &[]));
        let s = status_src(&f, &db, &clock);
        let evs = s.poll().await.unwrap();
        assert!(
            evs.iter().all(|e| e.kind != "session.cloud_activity"),
            "{evs:?}"
        );
    }

    #[tokio::test]
    async fn status_delete_only_for_owned_done_sessions() {
        let (f, db, clock) = setup();
        known(&db, Some(A), "cloud_idle", None);
        on_status(&f, &[(IA, "s1"), (IU, "s2")]);
        f.on(&sfile(IA), &status_json("done", &[]))
            .on("gh_api_delete_status", "");
        let s = status_src(&f, &db, &clock);
        s.poll().await.unwrap();
        s.poll().await.unwrap();
        // the unknown ref is neither read nor deleted; the owned one is deleted once
        assert_eq!(f.count(&sfile(IU)), 0);
        assert_eq!(f.count("gh_api_delete_status"), 1);
        let calls = f.calls.lock().unwrap();
        let del = calls
            .iter()
            .find(|c| c.0 == "gh_api_delete_status")
            .unwrap();
        assert_eq!(
            del.1.last().unwrap(),
            &format!("repos/acme/api/git/refs/heads/claude/neil-status/{IA}")
        );
    }

    #[tokio::test]
    async fn unknown_status_refs_are_never_touched_even_when_old() {
        let (f, db, clock) = setup();
        on_status(&f, &[(IU, "s2")]);
        let s = status_src(&f, &db, &clock);
        s.poll().await.unwrap();
        clock.store(NOW + 30 * 24 * 3600, Ordering::SeqCst);
        s.poll().await.unwrap();
        assert_eq!(f.count("gh_api_delete_status"), 0);
        assert_eq!(f.count(&sfile(IU)), 0);
        assert!(rows(&db).is_empty());
        // a legacy leftover is not deleted by the old path either while the layer is on
        assert_eq!(f.count("gh_api_delete_status"), 0);
    }

    #[tokio::test]
    async fn owned_status_ref_goes_when_archived_or_after_seven_days() {
        let (f, db, clock) = setup();
        let a = known(&db, Some(A), "cloud_idle", None);
        on_status(&f, &[(IA, "s1")]);
        f.on(&sfile(IA), &status_json("idle", &[]))
            .on("gh_api_delete_status", "");
        let s = status_src(&f, &db, &clock);
        s.poll().await.unwrap();
        assert_eq!(f.count("gh_api_delete_status"), 0, "alive and fresh");
        clock.store(NOW + 8 * 24 * 3600, Ordering::SeqCst);
        s.poll().await.unwrap();
        assert_eq!(f.count("gh_api_delete_status"), 1, "older than 7 days");

        let (f, db, clock) = setup();
        let a2 = known(&db, Some(A), "cloud_idle", None);
        db.archive(&a2.id, 5).unwrap();
        on_status(&f, &[(IA, "s1")]);
        f.on("gh_api_delete_status", "");
        let s = status_src(&f, &db, &clock);
        s.poll().await.unwrap();
        assert_eq!(f.count("gh_api_delete_status"), 1, "archived");
        let _ = a;
    }

    #[test]
    fn adopted_title_is_the_commit_subject_without_claude_prefix() {
        let (_f, db, clock) = setup();
        let src = status_src(&_f, &db, &clock);
        let sum = |subj: &str| SessionSummary {
            key: "k".into(),
            session_id: Some(A.into()),
            first_commit_at: 1,
            last_commit_at: 2,
            commits: 1,
            last_subject: subj.into(),
        };
        let t = |subj: &str| {
            let place = Place {
                parent: None,
                profile: "default".into(),
                state: "discovered",
                light: Light::Grey,
            };
            let id = src
                .adopt("acme/api", "claude/fix-retry", &sum(subj), place)
                .unwrap();
            db.get_session(&id).unwrap().title
        };
        assert_eq!(t("Merge claude/x into main"), "Merge x into main");
        assert_eq!(t("  "), "fix-retry");
    }

    fn activity(list: &[(&str, &str, i64)]) -> String {
        let v: Vec<_> = list
            .iter()
            .map(|(b, ty, t)| json!({"ref": format!("refs/heads/{b}"), "activity_type": ty, "timestamp": iso(*t), "actor": {"login": "octo"}}))
            .collect();
        ok(&json!(v).to_string())
    }
    fn owner_repos(list: &[(&str, i64)]) -> String {
        let v: Vec<_> = list
            .iter()
            .map(|(n, t)| json!({"full_name": n, "pushed_at": iso(*t), "archived": false}))
            .collect();
        ok(&json!(v).to_string())
    }
    const ORG: &str = "orgs/camunda/repos?sort=pushed&direction=desc&per_page=100";
    const ZACT: &str = "repos/camunda/zeebe/activity?actor=octo&time_period=month&per_page=100";
    const ZREFS: &str = "repos/camunda/zeebe/git/matching-refs/heads/claude";
    const ZMINE: &str = "repos/camunda/zeebe/commits?sha=claude/mine&per_page=50";
    const ZTHEIRS: &str = "repos/camunda/zeebe/commits?sha=claude/theirs&per_page=50";

    fn scoped(f: &Arc<Fake>, db: &Db, clock: &Arc<AtomicI64>) -> CloudDiscoverySource<Fx> {
        let mut s = src(f, db, clock);
        s.profile = "personal".into();
        s.scopes = vec![("work".into(), vec!["camunda/*".into()])];
        s.scan_account = false;
        s
    }

    #[tokio::test]
    async fn org_scope_adopts_only_the_users_branch_into_the_scoped_profile() {
        let (f, db, clock) = setup();
        f.on(USER, &ok(r#"{"login":"octo"}"#))
            .on(
                ORG,
                &owner_repos(&[
                    ("camunda/zeebe", NOW - 600),
                    ("camunda/old", NOW - 9 * 86400),
                ]),
            )
            .on(ZACT, &activity(&[("claude/mine", "push", NOW - 90)]))
            .on(
                ZREFS,
                &refs(&[("claude/mine", "s1"), ("claude/theirs", "s2")]),
            )
            .on(ZMINE, &commits(&[commit("m", Some(A), NOW - 60)]))
            .on(ZTHEIRS, &commits(&[commit("t", Some(B), NOW - 60)]));
        let s = scoped(&f, &db, &clock);
        let evs = s.poll().await.unwrap();
        assert_eq!(
            kinds(&evs),
            ["session.discovered", "session.cloud_activity"]
        );
        let all = rows(&db);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].cloud_session_id.as_deref(), Some(A));
        assert_eq!(all[0].profile, "work");
        assert_eq!(f.count(ZTHEIRS), 0, "a colleague's branch is never read");
        assert_eq!(
            f.count("repos/camunda/old/activity?actor=octo&time_period=month&per_page=100"),
            0
        );
        // the owner is listed once per ten minutes
        s.poll().await.unwrap();
        assert_eq!(f.count(ORG), 1);
        clock.store(NOW + 601, Ordering::SeqCst);
        s.poll().await.unwrap();
        assert_eq!(f.count(ORG), 2);
        assert_eq!(rows(&db).len(), 1);
    }

    #[tokio::test]
    async fn owner_listing_falls_back_and_a_failure_never_backs_off() {
        let (f, db, clock) = setup();
        f.on(USER, &ok(r#"{"login":"octo"}"#))
            .on(
                ORG,
                "HTTP/2.0 403 Forbidden\r\nX-GitHub-SSO: required; url=https://x\r\n\r\n{}",
            )
            .on(
                "users/me/repos?sort=pushed&direction=desc&per_page=100",
                &owner_repos(&[("me/tool", NOW - 60)]),
            );
        let mut s = scoped(&f, &db, &clock);
        s.scopes = vec![("work".into(), vec!["camunda/*".into(), "me/*".into()])];
        assert!(s.poll().await.is_ok());
        {
            let st = s.st();
            assert!(st.scope_errors["camunda"].contains("x-github-sso: required"));
            assert!(!st.scope_errors.contains_key("me"));
            assert_eq!(st.owners["me"].repos, ["me/tool"]);
        }
        // a 404 owner that is the login itself is read as the user's own repositories
        assert_eq!(
            f.count("orgs/me/repos?sort=pushed&direction=desc&per_page=100"),
            1
        );
        assert!(s.st().backoff.is_none());
    }

    #[tokio::test]
    async fn event_feed_repos_outside_every_scope_are_ignored() {
        let (f, db, clock) = setup();
        phone(&f, &[commit("a", Some(A), NOW - 60)]);
        let mut s = scoped(&f, &db, &clock);
        s.profile = "work".into();
        s.scan_account = true;
        s.poll().await.unwrap();
        assert_eq!(f.count(REFS), 0);
        assert!(rows(&db).is_empty());
        // without the scope the same repository is followed
        let (f, db, clock) = setup();
        phone(&f, &[commit("a", Some(A), NOW - 60)]);
        let mut s = scoped(&f, &db, &clock);
        s.scan_account = true;
        s.poll().await.unwrap();
        assert_eq!(rows(&db)[0].profile, "personal");
    }

    #[tokio::test]
    async fn colleagues_branches_in_an_event_feed_repo_are_not_read() {
        let (f, db, clock) = setup();
        f.on(USER, &ok(r#"{"login":"octo"}"#))
            .on(EVENTS, &events(&[("acme/api", "claude/mine")]))
            .on(ACT, &activity(&[("claude/mine", "push", NOW - 30)]))
            .on(REFS, &refs(&[("claude/mine", "s1"), ("claude/x", "s2")]))
            .on(
                "repos/acme/api/commits?sha=claude/mine&per_page=50",
                &commits(&[commit("m", Some(A), NOW - 60)]),
            );
        let s = src(&f, &db, &clock);
        s.poll().await.unwrap();
        assert_eq!(f.count(X), 0);
        assert_eq!(rows(&db).len(), 1);
    }

    #[tokio::test]
    async fn activity_alone_makes_a_branch_the_users_and_a_missing_endpoint_is_no_error() {
        let (f, db, clock) = setup();
        // the event feed lags: nothing in it, the activity API knows the push
        f.on(USER, &ok(r#"{"login":"octo"}"#))
            .on(EVENTS, &events(&[("acme/api", "claude/other")]))
            .on(
                ACT,
                &activity(&[
                    ("claude/x", "push", NOW - 30),
                    ("claude/old", "branch_deletion", NOW - 10),
                ]),
            )
            .on(REFS, &refs(&[("claude/x", "s1")]))
            .on(X, &commits(&[commit("a", Some(A), NOW - 60)]));
        let s = src(&f, &db, &clock);
        s.poll().await.unwrap();
        assert_eq!(rows(&db).len(), 1);
        // 403 / 404 of the endpoint: no activity info, no back-off
        let (f, db, clock) = setup();
        phone(&f, &[commit("a", Some(A), NOW - 60)]);
        f.on(ACT, "HTTP/2.0 403 Forbidden\r\n\r\n{}");
        let s = src(&f, &db, &clock);
        s.poll().await.unwrap();
        assert_eq!(rows(&db).len(), 1, "the event feed still decides");
        s.poll().await.unwrap();
        assert_eq!(f.count(ACT), 1, "left alone for a while");
    }

    #[tokio::test]
    async fn neil_started_row_is_followed_without_the_event_feed_and_gets_its_siblings() {
        let (f, db, clock) = setup();
        // stored as cse_, the trailer says session_
        let mine = SessionRow {
            updated_at: NOW - 100,
            ..row_of(Some("cse_01AbCdEfGhIjKlMn"), "in_cloud", None)
        };
        db.insert_session(&mine).unwrap();
        f.on(USER, &ok(r#"{"login":"octo"}"#))
            .on(ACT, &activity(&[("claude/x", "branch_creation", NOW - 90)]))
            .on(REFS, &refs(&[("claude/x", "s1")]))
            .on(
                X,
                &commits(&[
                    commit("b", Some(B), NOW - 30),
                    commit("a", Some(A), NOW - 60),
                ]),
            );
        let mut s = src(&f, &db, &clock);
        s.scan_account = false;
        let evs = s.poll().await.unwrap();
        assert_eq!(f.count(EVENTS), 0);
        let all = rows(&db);
        assert_eq!(all.len(), 2, "no duplicate of the Neil-started row");
        let kid = all.iter().find(|r| r.id != mine.id).unwrap();
        assert_eq!(kid.cloud_session_id.as_deref(), Some(B));
        assert_eq!(kid.parent_id.as_ref(), Some(&mine.id));
        let ours: Vec<_> = evs.iter().filter(|e| e.session_id == mine.id).collect();
        assert_eq!(ours.len(), 1);
        assert_eq!(ours[0].kind, "session.cloud_activity");
        // its sibling B committed later: A is over
        assert_eq!(ours[0].data["state"], "cloud_stale");
    }

    fn adopted(db: &Db, csid: &str, state: &str, updated: i64) -> SessionRow {
        let r = SessionRow {
            prompt_sha: cd::ADOPTED_MARK.into(),
            updated_at: updated,
            ..row_of(Some(csid), state, None)
        };
        db.insert_session(&r).unwrap();
        r
    }

    #[tokio::test]
    async fn old_finished_adopted_rows_are_archived_once_and_not_adopted_again() {
        let (f, db, clock) = setup();
        let five = NOW - 5 * 86400;
        let old = adopted(&db, A, "cloud_stale", five);
        let live = adopted(&db, B, "cloud_active", NOW - 60);
        let mine = known(&db, Some(C), "cloud_stale", None);
        phone(&f, &[commit("a", Some(A), five)]);
        let s = src(&f, &db, &clock);
        assert!(s.poll().await.unwrap().is_empty());
        let get = |id: &SessionId| db.get_session(id).unwrap();
        assert!(get(&old.id).archived_at.is_some());
        assert!(get(&live.id).archived_at.is_none());
        assert!(
            get(&mine.id).archived_at.is_none(),
            "Neil-started rows stay"
        );
        assert!(s.poll().await.unwrap().is_empty());
        assert_eq!(rows(&db).len(), 3);
    }

    #[tokio::test]
    async fn adopted_rows_follow_the_scopes() {
        let (f, db, clock) = setup();
        let base = SessionRow {
            prompt_sha: cd::ADOPTED_MARK.into(),
            updated_at: NOW - 60,
            profile: "personal".into(),
            ..row_of(Some(A), "cloud_active", None)
        };
        let r = SessionRow {
            repo: Some("camunda/zeebe".into()),
            ..base.clone()
        };
        db.insert_session(&r).unwrap();
        let b = SessionRow {
            id: SessionId::new(),
            cloud_session_id: Some(B.into()),
            repo: Some("elsewhere/x".into()),
            ..base
        };
        db.insert_session(&b).unwrap();
        let mut s = scoped(&f, &db, &clock);
        s.profile = "work".into();
        s.serves = vec!["personal".into()];
        s.poll().await.unwrap();
        assert_eq!(db.get_session(&r.id).unwrap().profile, "work");
        // Out of every scope: kept (hidden by the view filter, never archived).
        assert!(db.get_session(&b.id).unwrap().archived_at.is_none());
    }

    fn configured_scope(slug: &str) -> neil_core::scope_filter::ScopeFn {
        let cfg: neil_core::config::Config =
            toml::from_str(&format!("[[repos]]\nslug = \"{slug}\"\n")).unwrap();
        let f = Arc::new(neil_core::scope_filter::ScopeFilter::new(&cfg));
        Arc::new(move || f.clone())
    }

    #[tokio::test]
    async fn nothing_outside_the_configured_repos_is_adopted() {
        let (f, db, clock) = setup();
        phone(&f, &[commit("a", Some(A), NOW - 60)]);
        let mut s = src(&f, &db, &clock);
        s.scope = configured_scope("other/x");
        s.poll().await.unwrap();
        assert!(rows(&db).is_empty(), "acme/api is not in neil.toml");
        // The same feed with the repository listed: adopted.
        let (f, db, clock) = setup();
        phone(&f, &[commit("a", Some(A), NOW - 60)]);
        let mut s = src(&f, &db, &clock);
        s.scope = configured_scope("acme/api");
        s.poll().await.unwrap();
        assert_eq!(rows(&db).len(), 1);
    }
}
