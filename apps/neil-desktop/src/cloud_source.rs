//! `cloud_discovery` source (docs/design/cloud-discovery.md): finds Claude Code cloud sessions
//! Neil did not start, from what they leave on GitHub (`claude/*` branches and the
//! `Claude-Session` commit trailer), read with the user's own `gh` login. Read-only: the one
//! write is the one-time delete of a leftover `claude/neil-status/*` branch.
use crate::source::{Source, SourceError};
use async_trait::async_trait;
use neil_core::{
    Light, NewEvent, RepoSlug, SessionId,
    cloud_discovery::{self as cd, PushedRef, SessionSummary},
};
use neil_github::GhError;
use neil_runner::{
    ApiPath, ClaudeBranch, CloudSessionRef, Etag, Exec, Login, Runner, SafeDir, Shape,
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
/// Most `commits` reads per tick; the rest wait for the next one.
const MAX_COMMIT_READS: usize = 10;
/// A repository found only through the user's event feed stays watched this long.
const ACCOUNT_REPO_TTL: i64 = 14 * 24 * 3600;
/// A repository with no change for this long is looked at every `IDLE_EVERY`th tick.
const IDLE_AFTER: i64 = 24 * 3600;
const IDLE_EVERY: u64 = 10;
/// Back-off after a failed read: first wait, doubling up to the cap.
const FIRST_WAIT: i64 = 60;
const MAX_WAIT: i64 = 30 * 60;
/// A repository that answered 404 is left alone this long.
const MISSING_WAIT: i64 = 3600;
const TITLE_MAX: usize = 160;

pub struct CloudDiscoverySource<E: Exec> {
    pub id: String,
    pub runner: Arc<Runner<E>>,
    pub db: Db,
    pub now: Arc<dyn Fn() -> i64 + Send + Sync>,
    /// Repositories always watched (`source.repos`, `[[repos]]`, profile repos), `owner/name`.
    pub repos: Vec<String>,
    pub scan_account: bool,
    pub adopt_max_age_secs: i64,
    /// Profile an adopted session gets.
    pub profile: String,
    pub call_timeout: Duration,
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
    tick: u64,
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
    last_change: i64,
    skip_until: i64,
}

#[derive(PartialEq)]
struct Memo {
    state: &'static str,
    last_commit_at: i64,
    commits: u32,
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
            adopt_max_age_secs: 30 * 24 * 3600,
            profile: "default".into(),
            call_timeout: Duration::from_secs(20),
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
            403 | 429 => Err(Fail::Backoff(format!("HTTP {} (rate limit?)", r.status))),
            401 => Err(Fail::Backoff(
                "gh is not authenticated: run `gh auth login`".into(),
            )),
            c => Err(Fail::Backoff(format!("HTTP {c}"))),
        }
    }

    /// Account scan: the login (once), then the user's event feed. Feeds `account` / `own`.
    async fn scan_events(&self, now: i64) -> Result<(), Fail> {
        if self.st().login.is_none() {
            let Fetched::Fresh(_, body) = self.get(ApiPath::User, None).await? else {
                return Ok(());
            };
            let login = cd::parse_user_login(&body)
                .filter(|l| Login::new(l).is_ok())
                .ok_or_else(|| Fail::Backoff("gh api user: no login".into()))?;
            self.st().login = Some(login);
        }
        let (login, etag) = {
            let st = self.st();
            (st.login.clone().unwrap_or_default(), st.events_etag.clone())
        };
        let Ok(login) = Login::new(&login) else {
            return Ok(());
        };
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

    /// Repositories to look at: configured first, then account-found (newest first).
    fn watch_list(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = vec![];
        for r in &self.repos {
            let lc = r.to_ascii_lowercase();
            if !out.iter().any(|(l, _)| *l == lc) {
                out.push((lc, r.clone()));
            }
        }
        let st = self.st();
        let mut acc: Vec<_> = st.account.iter().collect();
        acc.sort_by(|a, b| b.1.1.cmp(&a.1.1).then(a.0.cmp(b.0)));
        for (lc, (name, _)) in acc {
            if !out.iter().any(|(l, _)| l == lc) {
                out.push((lc.clone(), name.clone()));
            }
        }
        out.truncate(MAX_REPOS);
        out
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
        let etag = {
            let mut st = self.st();
            let tick = st.tick;
            let r = st.repos.entry(lc.to_string()).or_default();
            if r.name.is_empty() {
                r.name = name.to_string();
                if r.last_change == 0 {
                    r.last_change = now;
                }
            }
            if now < r.skip_until
                || (now - r.last_change > IDLE_AFTER && !tick.is_multiple_of(IDLE_EVERY))
            {
                return Ok(vec![]);
            }
            r.etag.clone()
        };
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
        let new: BTreeMap<String, String> = cd::parse_refs(&body).into_iter().collect();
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
    /// checkout Neil already knows for that repository.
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
            let Some(dir) = self.checkout_of(lc) else {
                continue;
            };
            self.st().cleaned.insert(key);
            let run = self.runner.run(Shape::GitDeleteStatus { dir, session });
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

    /// Branches whose commits are not read for their current sha yet, oldest repo first.
    fn pending_reads(&self) -> Vec<(String, String, String, String)> {
        let st = self.st();
        let mut v: Vec<_> = st
            .repos
            .iter()
            .flat_map(|(lc, r)| {
                r.refs
                    .iter()
                    .flatten()
                    .filter(move |(b, sha)| {
                        !b.starts_with(cd::BRANCH_PREFIX) && r.read.get(*b) != Some(*sha)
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
        let s = cd::parse_commits(&body, name, branch);
        let mut st = self.st();
        if let Some(r) = st.repos.get_mut(lc) {
            r.read.insert(branch.to_string(), sha.to_string());
            r.summaries.insert(branch.to_string(), s);
        }
        Ok(())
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
        let mut root_id: Option<SessionId> = rows[root]
            .as_ref()
            .filter(|r| r.archived_at.is_none())
            .map(|r| r.id.clone());
        let order = std::iter::once(root).chain((0..group.len()).filter(|i| *i != root));
        for i in order {
            let s = &group[i];
            let state = cd::activity_state(s.last_commit_at, now);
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
                    let Some(id) = self.adopt(repo, branch, s, parent) else {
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
        parent: Option<SessionId>,
    ) -> Option<SessionId> {
        let id = SessionId::new();
        let subject: String = s.last_subject.chars().take(TITLE_MAX).collect();
        let row = SessionRow {
            id: id.clone(),
            parent_id: parent,
            env_id: "default".into(),
            repo: Some(repo.to_string()),
            title: format!("{branch} · {subject}"),
            status: SessionStatus::Exited,
            state: "discovered".into(),
            light: Light::Blue,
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
            profile: self.profile.clone(),
            location: "cloud".into(),
            work_dir: None,
            agent: "claude".into(),
        };
        self.db.insert_session(&row).ok()?;
        Some(id)
    }

    /// Back off after a failed read.
    fn failed(&self, why: String, now: i64) -> SourceError {
        let mut st = self.st();
        let wait = st
            .backoff
            .map_or(FIRST_WAIT, |(_, w)| (w * 2).clamp(FIRST_WAIT, MAX_WAIT));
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
        // Step 2: refs of every watched repository.
        let mut gone_all: Vec<(String, Vec<SessionSummary>)> = vec![];
        for (lc, name) in self.watch_list() {
            match self.refresh_refs(&lc, &name, now).await {
                Ok(gone) => gone_all.extend(gone),
                Err(Fail::Missing) => {}
                Err(Fail::Backoff(why)) => return Err(self.failed(why, now)),
            }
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
            self.clean_leftovers(&lc, leftovers).await;
        }
        // Step 3: commits of the branches whose tip moved (capped per tick).
        for (lc, name, branch, sha) in self.pending_reads() {
            if let Err(Fail::Backoff(why)) = self.read_commits(&lc, &name, &branch, &sha).await {
                return Err(self.failed(why, now));
            }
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
        let configured = self.configured();
        let mut work: Vec<(String, String, Vec<SessionSummary>, bool)> = {
            let st = self.st();
            st.repos
                .iter()
                .flat_map(|(lc, r)| {
                    r.summaries.iter().map(|(b, g)| {
                        let owned = configured.contains(lc)
                            || st.own.contains_key(&(lc.clone(), b.clone()));
                        (r.name.clone(), b.clone(), g.clone(), owned)
                    })
                })
                .collect()
        };
        work.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
        for (repo, branch, group, owned) in work {
            self.process_branch(&repo, &branch, &group, owned, now, &mut out);
        }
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
    const REFS: &str = "repos/acme/api/git/matching-refs/heads/claude/";
    const X: &str = "repos/acme/api/commits?sha=claude/x&per_page=50";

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
            let Some(stdout) = reply else {
                return Err(RunnerError::Io(format!("unscripted {key}")));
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
        let r = SessionRow {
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
        };
        db.insert_session(&r).unwrap();
        r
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
        assert_eq!(r.title, "claude/x · add the thing");
        assert_eq!(
            (r.status, r.state.as_str(), r.light, r.location.as_str()),
            (SessionStatus::Exited, "discovered", Light::Blue, "cloud")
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
    async fn configured_repo_needs_no_account_scan() {
        let (f, db, clock) = setup();
        f.on(REFS, &refs(&[("claude/x", "s1")]))
            .on(X, &commits(&[commit("a", Some(A), NOW - 60)]));
        let mut s = src(&f, &db, &clock);
        s.repos = vec!["acme/api".into()];
        s.scan_account = false;
        s.poll().await.unwrap();
        assert_eq!(rows(&db).len(), 1);
        assert!(
            f.keys()
                .iter()
                .all(|k| k != USER && !k.starts_with("users/"))
        );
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
        f.on(REFS, &refs(&list));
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
        known(&db, None, "done", Some(t.path()));
        f.on(REFS, &refs(&[("claude/neil-status/01AbCdEfGhIj", "s")]))
            .on("git_delete_status", "");
        let mut s = src(&f, &db, &clock);
        s.repos = vec!["acme/api".into()];
        s.scan_account = false;
        s.poll().await.unwrap();
        s.poll().await.unwrap();
        assert_eq!(f.count("git_delete_status"), 1);
        assert!(f.keys().iter().all(|k| !k.contains("/commits?")));
        assert_eq!(rows(&db).len(), 1);
        let calls = f.calls.lock().unwrap();
        let del = calls.iter().find(|c| c.0 == "git_delete_status").unwrap();
        assert_eq!(
            del.1.last().unwrap(),
            "refs/heads/claude/neil-status/01AbCdEfGhIj"
        );
    }

    #[tokio::test]
    async fn leftover_status_branches_without_a_checkout_are_ignored() {
        let (f, db, clock) = setup();
        f.on(REFS, &refs(&[("claude/neil-status/01AbCdEfGhIj", "s")]));
        let mut s = src(&f, &db, &clock);
        s.repos = vec!["acme/api".into()];
        s.scan_account = false;
        s.poll().await.unwrap();
        assert_eq!(f.count("git_delete_status"), 0);
        assert!(rows(&db).is_empty());
    }
}
