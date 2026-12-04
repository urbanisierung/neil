//! `cloud_api` source (docs/design/cloud-api.md): the cloud sessions of one profile's claude.ai
//! login, as the local `claude` CLI lists them. Neil reads no token: the CLI uses its own login.
//! Read-only towards the service. Finds sessions with no commit, on any repository, with the
//! real busy / idle state and the real parent. While it works for a profile, `cloud_discovery`
//! stops adopting for that profile and only adds commit facts.
use crate::source::{Source, SourceError};
use async_trait::async_trait;
use neil_backend::{CloudHostError, CloudList};
use neil_core::{
    Light, NewEvent, SessionId,
    cloud_api::{self, CloudSession, Unavailable},
    cloud_discovery as cd,
};
use neil_storage::{Db, SessionFilter, SessionRow, SessionStatus};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};

/// First retry after a failed poll; doubles up to [`MAX_WAIT`].
const FIRST_WAIT: i64 = 60;
const MAX_WAIT: i64 = 30 * 60;
/// Wait after a refusal only the user can lift (login, policy, old CLI).
const USER_WAIT: i64 = 5 * 60;

/// Profiles whose last `cloud_api` poll listed their sessions. Shared with `cloud_discovery`.
pub type ApiServed = Arc<Mutex<HashSet<String>>>;

/// True when the list of `profile` currently comes from the API.
pub fn served(set: &ApiServed, profile: &str) -> bool {
    set.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .contains(profile)
}

/// States this source sets. `cloud_discovery` does not replace them with commit activity.
pub fn api_state(state: &str) -> bool {
    matches!(
        state,
        "cloud_busy" | "cloud_idle" | "cloud_waiting" | "cloud_failed" | "cloud_unknown"
    )
}

/// Lists the sessions: `(now, adopt_max_age_secs)`. Blocking (starts a process).
pub type Lister = Arc<dyn Fn(i64, i64) -> Result<CloudList, CloudHostError> + Send + Sync>;

pub struct CloudApiSource {
    pub id: String,
    /// The profile whose login is asked; adopted rows get it.
    pub profile: String,
    pub db: Db,
    pub now: Arc<dyn Fn() -> i64 + Send + Sync>,
    pub lister: Lister,
    pub adopt_max_age_secs: i64,
    /// Other profiles that use the same claude login: served by this source too.
    pub serves: Vec<String>,
    /// `cloud_scope` of the profiles of this login: (profile, `owner/*` | `owner/name`). A
    /// session of a repository goes to the first profile whose scope matches; with a scope on
    /// `profile` itself, a repository that matches none is not adopted.
    pub scopes: Vec<(String, Vec<String>)>,
    pub served: ApiServed,
    state: Mutex<St>,
}

#[derive(Default)]
struct St {
    /// No poll before `.0`; `.1` is the last wait.
    backoff: Option<(i64, i64)>,
    /// The last failure reported, so the same one is logged once.
    reported: Option<String>,
    /// Last state emitted per row.
    memo: HashMap<SessionId, &'static str>,
}

fn light_of(state: &str) -> Light {
    match state {
        "cloud_busy" => Light::Green,
        "cloud_idle" => Light::Blue,
        "cloud_waiting" => Light::Red,
        "cloud_failed" => Light::Red,
        "cloud_unknown" => Light::Unknown,
        _ => Light::Grey,
    }
}

impl CloudApiSource {
    pub fn new(
        id: String,
        profile: String,
        db: Db,
        now: Arc<dyn Fn() -> i64 + Send + Sync>,
        lister: Lister,
        served: ApiServed,
    ) -> Self {
        Self {
            id,
            profile,
            db,
            now,
            lister,
            adopt_max_age_secs: 3 * 24 * 3600,
            serves: vec![],
            scopes: vec![],
            served,
            state: Mutex::default(),
        }
    }

    fn st(&self) -> std::sync::MutexGuard<'_, St> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn set_served(&self, on: bool) {
        let mut s = self
            .served
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for p in std::iter::once(&self.profile).chain(&self.serves) {
            if on {
                s.insert(p.clone());
            } else {
                s.remove(p);
            }
        }
    }

    /// Back off and say why, once per distinct reason.
    fn failed(&self, e: &CloudHostError, now: i64) -> Result<Vec<NewEvent>, SourceError> {
        self.set_served(false);
        let (why, user) = match e {
            CloudHostError::Unavailable(u) => (u.hint().to_string(), !u.retry()),
            CloudHostError::NoAnswer => (Unavailable::Unsupported.hint().to_string(), true),
            CloudHostError::Spawn(_) => (e.to_string(), true),
        };
        let mut st = self.st();
        let wait = if user {
            USER_WAIT
        } else {
            st.backoff
                .map_or(FIRST_WAIT, |(_, w)| (w * 2).clamp(FIRST_WAIT, MAX_WAIT))
        };
        st.backoff = Some((now + wait, wait));
        if st.reported.as_deref() == Some(why.as_str()) {
            return Ok(vec![]);
        }
        st.reported = Some(why.clone());
        Err(SourceError::Failed(format!(
            "cloud sessions of profile {}: {why} GitHub discovery is used meanwhile.",
            self.profile
        )))
    }

    /// Profile of a new row (`None`: its repository is out of every scope, not adopted). A
    /// session with no repository goes to this source's profile.
    fn route_of(&self, s: &CloudSession) -> Option<String> {
        let Some(repo) = s.repo.as_deref() else {
            return Some(self.profile.clone());
        };
        let p: Vec<_> = self
            .scopes
            .iter()
            .map(|(n, sc)| (n.clone(), Some(sc.clone())))
            .collect();
        cd::route(&p, &self.profile, repo)
    }

    fn mine(&self, profile: &str) -> bool {
        profile == self.profile || self.serves.iter().any(|p| p == profile)
    }

    fn insert(
        &self,
        s: &CloudSession,
        state: &'static str,
        profile: String,
        now: i64,
    ) -> Option<SessionId> {
        let id = SessionId::new();
        let title = if !s.title.is_empty() {
            s.title.clone()
        } else if let Some(b) = &s.branch {
            b.replace("claude/", "")
        } else {
            "cloud session".to_string()
        };
        let row = SessionRow {
            id: id.clone(),
            parent_id: None,
            env_id: "default".into(),
            repo: s.repo.clone(),
            title,
            status: SessionStatus::Exited,
            state: state.into(),
            light: light_of(state),
            pid: None,
            cloud_session_id: Some(s.id.clone()),
            prompt_sha: cd::ADOPTED_MARK.into(),
            created_at: s.created_at.or(s.last_event_at).unwrap_or(now),
            updated_at: s.last_event_at.unwrap_or(now),
            archived_at: None,
            profile,
            location: "cloud".into(),
            work_dir: None,
            agent: "claude".into(),
        };
        self.db.insert_session(&row).ok()?;
        Some(id)
    }

    /// True when `ancestor` is `id` or one of its ancestors.
    fn is_ancestor(&self, ancestor: &SessionId, id: &SessionId) -> bool {
        let mut cur = Some(id.clone());
        for _ in 0..64 {
            let Some(c) = cur else { return false };
            if c == *ancestor {
                return true;
            }
            cur = self.db.get_session(&c).ok().and_then(|r| r.parent_id);
        }
        true
    }

    fn live_row(&self, cloud_id: &str) -> Option<SessionRow> {
        self.db
            .find_by_cloud_session_id(cloud_id)
            .ok()
            .flatten()
            .filter(|r| r.archived_at.is_none())
    }

    /// Database work for one listed session; returns nothing for a row Neil must not touch.
    fn apply_one(&self, s: &CloudSession, now: i64, out: &mut Vec<NewEvent>) {
        let state = s.state();
        let found = self.db.find_by_cloud_session_id(&s.id).ok().flatten();
        let (id, current) = match found {
            Some(r) if r.archived_at.is_some() => return,
            // Neil hosts its launcher right now, or it is not a cloud row: not ours.
            Some(r) if r.location != "cloud" || r.status != SessionStatus::Exited => return,
            Some(r) => {
                if s.archived() && cd::is_adopted(&r.prompt_sha) {
                    // archived in the service: gone from Neil's list too
                    let _ = self.db.archive(&r.id, now);
                    self.st().memo.remove(&r.id);
                    return;
                }
                (r.id, Some(r.state))
            }
            None => {
                if !s.adoptable(now, self.adopt_max_age_secs) {
                    return;
                }
                let Some(profile) = self.route_of(s) else {
                    return;
                };
                let Some(id) = self.insert(s, state, profile, now) else {
                    return;
                };
                out.push(NewEvent {
                    session_id: id.clone(),
                    kind: "session.discovered".into(),
                    data: serde_json::json!({
                        "repo": s.repo,
                        "branch": s.branch,
                        "url": neil_core::claude_ai::session_url(&s.id),
                        "source": "cloud_api",
                        "origin": s.origin,
                        // the real parent, as the service names it (the UI draws a true link)
                        "parent": s.parent,
                    }),
                });
                (id, None)
            }
        };
        // a pull request is the result of the session: only real work replaces it
        if current.as_deref() == Some("cloud_pr")
            && !matches!(state, "cloud_busy" | "cloud_waiting")
        {
            return;
        }
        let mut st = self.st();
        let changed = match st.memo.get(&id) {
            Some(m) => *m != state,
            None => current.as_deref() != Some(state),
        };
        st.memo.insert(id.clone(), state);
        drop(st);
        if changed {
            out.push(NewEvent {
                session_id: id,
                kind: "session.cloud_status".into(),
                data: serde_json::json!({
                    "state": state,
                    "source": "cloud_api",
                    "worker": s.worker,
                    "connected": s.connected,
                    "needs_action": s.needs_action,
                    "category": s.status_category,
                }),
            });
        }
    }

    /// The real parent of adopted rows (a row Neil started keeps the parent Neil gave it).
    fn apply_parents(&self, sessions: &[CloudSession]) {
        for (child, parent) in cloud_api::parent_links(sessions) {
            let (Some(c), Some(p)) = (self.live_row(&child), self.live_row(&parent)) else {
                continue;
            };
            if !cd::is_adopted(&c.prompt_sha)
                || c.parent_id.as_ref() == Some(&p.id)
                || self.is_ancestor(&c.id, &p.id)
            {
                continue;
            }
            let _ = self.db.set_parent(&c.id, Some(&p.id));
        }
    }

    /// Adopted rows of this login's profiles that are at rest and older than the adopt age, or
    /// whose repository left every scope: archived. Rows Neil started are never archived.
    fn cleanup(&self, now: i64) {
        let Ok(rows) = self.db.list_sessions(SessionFilter::default()) else {
            return;
        };
        for r in rows {
            let at_rest = matches!(
                r.state.as_str(),
                "discovered" | "cloud_idle" | "cloud_done" | "cloud_unknown" | "cloud_failed"
            );
            if !cd::is_adopted(&r.prompt_sha)
                || !self.mine(&r.profile)
                || r.location != "cloud"
                || r.status != SessionStatus::Exited
            {
                continue;
            }
            let out_of_scope = r.repo.as_deref().is_some_and(|repo| {
                let p: Vec<_> = self
                    .scopes
                    .iter()
                    .map(|(n, sc)| (n.clone(), Some(sc.clone())))
                    .collect();
                cd::route(&p, &self.profile, repo).is_none()
            });
            if out_of_scope || (at_rest && now - r.updated_at > self.adopt_max_age_secs) {
                let _ = self.db.archive(&r.id, now);
                self.st().memo.remove(&r.id);
            }
        }
    }
}

#[async_trait]
impl Source for CloudApiSource {
    fn id(&self) -> &str {
        &self.id
    }

    async fn poll(&self) -> Result<Vec<NewEvent>, SourceError> {
        let now = (self.now)();
        if self.st().backoff.is_some_and(|(until, _)| now < until) {
            return Ok(vec![]);
        }
        let (lister, age) = (self.lister.clone(), self.adopt_max_age_secs);
        let listed = tokio::task::spawn_blocking(move || lister(now, age))
            .await
            .unwrap_or(Err(CloudHostError::NoAnswer));
        let list = match listed {
            Ok(l) => l,
            Err(e) => return self.failed(&e, now),
        };
        {
            let mut st = self.st();
            st.backoff = None;
            st.reported = None;
        }
        self.set_served(true);
        let mut out = vec![];
        for s in &list.sessions {
            self.apply_one(s, now, &mut out);
        }
        self.apply_parents(&list.sessions);
        self.cleanup(now);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicI64, Ordering};

    const A: &str = "session_01AAAAAAAAAAAAAAAAAAAAAA";
    const B: &str = "session_01BBBBBBBBBBBBBBBBBBBBBB";
    const NOW: i64 = 1_796_382_000;
    const DAY: i64 = 86_400;

    type Answers = Arc<Mutex<Vec<Result<CloudList, CloudHostError>>>>;

    fn sess(id: &str, worker: &str, age: i64) -> CloudSession {
        CloudSession {
            id: id.into(),
            title: format!("title of {id}"),
            lifecycle: "active".into(),
            worker: worker.into(),
            repo: Some("acme/app".into()),
            branch: Some("claude/x".into()),
            created_at: Some(NOW - age - 60),
            last_event_at: Some(NOW - age),
            ..Default::default()
        }
    }

    fn list(sessions: Vec<CloudSession>) -> Result<CloudList, CloudHostError> {
        Ok(CloudList {
            sessions,
            partial: false,
            pages: 1,
            ..Default::default()
        })
    }

    /// A source whose lister returns the queued answers in order (the last one repeats).
    fn src(db: &Db, clock: &Arc<AtomicI64>) -> (CloudApiSource, Answers, ApiServed) {
        let answers: Answers = Arc::default();
        let served: ApiServed = Arc::default();
        let (a, c) = (answers.clone(), clock.clone());
        let lister: Lister = Arc::new(move |_, _| {
            let mut q = a.lock().unwrap();
            if q.len() > 1 {
                q.remove(0)
            } else {
                q[0].clone()
            }
        });
        let s = CloudApiSource::new(
            "cloud-api".into(),
            "work".into(),
            db.clone(),
            Arc::new(move || c.load(Ordering::SeqCst)),
            lister,
            served.clone(),
        );
        (s, answers, served)
    }

    fn setup() -> (Db, Arc<AtomicI64>) {
        (Db::open_in_memory().unwrap(), Arc::new(AtomicI64::new(NOW)))
    }

    fn rows(db: &Db) -> Vec<SessionRow> {
        db.list_sessions(SessionFilter {
            include_archived: true,
            ..SessionFilter::default()
        })
        .unwrap()
    }

    fn kinds(evs: &[NewEvent]) -> Vec<(&str, &str)> {
        evs.iter()
            .map(|e| (e.kind.as_str(), e.data["state"].as_str().unwrap_or("")))
            .collect()
    }

    fn known(db: &Db, csid: &str, state: &str, prompt_sha: &str) -> SessionRow {
        let r = SessionRow {
            id: SessionId::new(),
            parent_id: None,
            env_id: "default".into(),
            repo: Some("acme/app".into()),
            title: "started here".into(),
            status: SessionStatus::Exited,
            state: state.into(),
            light: Light::Green,
            pid: None,
            cloud_session_id: Some(csid.into()),
            prompt_sha: prompt_sha.into(),
            created_at: NOW - 10,
            updated_at: NOW - 10,
            archived_at: None,
            profile: "default".into(),
            location: "cloud".into(),
            work_dir: None,
            agent: "claude".into(),
        };
        db.insert_session(&r).unwrap();
        r
    }

    #[tokio::test]
    async fn adopts_a_session_without_commits_and_reports_its_state_once() {
        let (db, clock) = setup();
        let (s, answers, served_set) = src(&db, &clock);
        let mut phone = sess(A, "running", 60);
        phone.origin = "ios".into();
        phone.repo = None;
        phone.branch = None;
        answers.lock().unwrap().push(list(vec![phone]));
        let evs = s.poll().await.unwrap();
        assert_eq!(
            kinds(&evs),
            [
                ("session.discovered", ""),
                ("session.cloud_status", "cloud_busy")
            ]
        );
        assert_eq!(evs[0].data["source"], "cloud_api");
        assert_eq!(evs[0].data["origin"], "ios");
        let r = &rows(&db)[0];
        assert_eq!(r.cloud_session_id.as_deref(), Some(A));
        assert_eq!((r.profile.as_str(), r.location.as_str()), ("work", "cloud"));
        assert_eq!(r.title, format!("title of {A}"));
        assert!(cd::is_adopted(&r.prompt_sha));
        assert!(served(&served_set, "work"));
        // same answer again: nothing new, no second row
        assert!(s.poll().await.unwrap().is_empty());
        assert_eq!(rows(&db).len(), 1);
    }

    #[tokio::test]
    async fn state_changes_are_reported_and_old_or_archived_sessions_are_not_adopted() {
        let (db, clock) = setup();
        let (s, answers, _) = src(&db, &clock);
        let mut old = sess(B, "idle", 9 * DAY);
        old.title = "old".into();
        let mut gone = sess("session_01CCCCCCCCCCCCCCCCCCCCCC", "idle", 60);
        gone.lifecycle = "archived".into();
        {
            let mut q = answers.lock().unwrap();
            q.push(list(vec![sess(A, "running", 60), old, gone]));
            let mut waiting = sess(A, "requires_action", 30);
            waiting.needs_action = true;
            q.push(list(vec![waiting]));
        }
        s.poll().await.unwrap();
        assert_eq!(rows(&db).len(), 1);
        let evs = s.poll().await.unwrap();
        assert_eq!(kinds(&evs), [("session.cloud_status", "cloud_waiting")]);
        assert_eq!(evs[0].data["needs_action"], true);
    }

    #[tokio::test]
    async fn known_rows_get_no_second_row_and_keep_their_result() {
        let (db, clock) = setup();
        let (s, answers, _) = src(&db, &clock);
        let mine = known(&db, A, "in_cloud", "abc123");
        let pr = known(&db, B, "cloud_pr", cd::ADOPTED_MARK);
        answers
            .lock()
            .unwrap()
            .push(list(vec![sess(A, "idle", 60), sess(B, "idle", 60)]));
        let evs = s.poll().await.unwrap();
        assert_eq!(rows(&db).len(), 2);
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].session_id, mine.id);
        assert_eq!(kinds(&evs), [("session.cloud_status", "cloud_idle")]);
        // work on a session with a PR does show
        answers.lock().unwrap()[0] = list(vec![sess(B, "running", 10)]);
        let evs = s.poll().await.unwrap();
        assert_eq!(evs[0].session_id, pr.id);
        assert_eq!(kinds(&evs), [("session.cloud_status", "cloud_busy")]);
    }

    #[tokio::test]
    async fn rows_neil_hosts_and_archived_rows_are_left_alone() {
        let (db, clock) = setup();
        let (s, answers, _) = src(&db, &clock);
        let live = known(&db, A, "working", "abc123");
        db.update_status(&live.id, SessionStatus::Exited, SessionStatus::Running)
            .unwrap();
        let arch = known(&db, B, "cloud_idle", cd::ADOPTED_MARK);
        db.archive(&arch.id, NOW).unwrap();
        answers
            .lock()
            .unwrap()
            .push(list(vec![sess(A, "idle", 60), sess(B, "running", 60)]));
        assert!(s.poll().await.unwrap().is_empty());
        assert_eq!(rows(&db).len(), 2);
    }

    #[tokio::test]
    async fn archived_in_the_service_archives_the_adopted_row_only() {
        let (db, clock) = setup();
        let (s, answers, _) = src(&db, &clock);
        let adopted = known(&db, A, "cloud_idle", cd::ADOPTED_MARK);
        let mine = known(&db, B, "cloud_idle", "abc123");
        let (mut a, mut b) = (sess(A, "idle", 60), sess(B, "idle", 60));
        a.lifecycle = "archived".into();
        b.lifecycle = "archived".into();
        answers.lock().unwrap().push(list(vec![a, b]));
        let evs = s.poll().await.unwrap();
        assert!(db.get_session(&adopted.id).unwrap().archived_at.is_some());
        assert!(db.get_session(&mine.id).unwrap().archived_at.is_none());
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].session_id, mine.id);
        assert_eq!(kinds(&evs), [("session.cloud_status", "cloud_done")]);
    }

    #[tokio::test]
    async fn real_parent_links_are_set_without_cycles() {
        let (db, clock) = setup();
        let (s, answers, _) = src(&db, &clock);
        let mut child = sess(B, "idle", 60);
        child.parent = Some(A.into());
        child.origin = cloud_api::ORIGIN_CHILD.into();
        answers
            .lock()
            .unwrap()
            .push(list(vec![child, sess(A, "running", 30)]));
        s.poll().await.unwrap();
        let all = rows(&db);
        let parent = all
            .iter()
            .find(|r| r.cloud_session_id.as_deref() == Some(A))
            .unwrap();
        let kid = all
            .iter()
            .find(|r| r.cloud_session_id.as_deref() == Some(B))
            .unwrap();
        assert_eq!(kid.parent_id.as_ref(), Some(&parent.id));
        assert_eq!(parent.parent_id, None);
    }

    #[tokio::test]
    async fn failures_back_off_are_said_once_and_hand_over_to_discovery() {
        let (db, clock) = setup();
        let (s, answers, served_set) = src(&db, &clock);
        {
            let mut q = answers.lock().unwrap();
            q.push(list(vec![]));
            q.push(Err(CloudHostError::Unavailable(Unavailable::Policy)));
        }
        s.poll().await.unwrap();
        assert!(served(&served_set, "work"));
        let e = s.poll().await.unwrap_err().to_string();
        assert!(
            e.contains("organization") && e.contains("profile work"),
            "{e}"
        );
        assert!(!served(&served_set, "work"));
        // inside the wait: no call, no message
        assert!(s.poll().await.unwrap().is_empty());
        // after the wait, the same reason is not said again
        clock.fetch_add(USER_WAIT + 1, Ordering::SeqCst);
        assert!(s.poll().await.unwrap().is_empty());
        // it works again
        answers.lock().unwrap()[0] = list(vec![sess(A, "idle", 60)]);
        clock.fetch_add(USER_WAIT + 1, Ordering::SeqCst);
        assert_eq!(s.poll().await.unwrap().len(), 2);
        assert!(served(&served_set, "work"));
    }

    #[tokio::test]
    async fn cloud_scope_routes_rows_between_the_profiles_of_one_login() {
        let (db, clock) = setup();
        let (mut s, answers, served_set) = src(&db, &clock);
        s.serves = vec!["oss".into()];
        s.scopes = vec![
            ("work".into(), vec!["acme/*".into()]),
            ("oss".into(), vec!["me/tools".into()]),
        ];
        let at = |id: &str, repo: Option<&str>| {
            let mut x = sess(id, "idle", 60);
            x.repo = repo.map(str::to_string);
            x
        };
        const C: &str = "session_01CCCCCCCCCCCCCCCCCCCCCC";
        const D: &str = "session_01DDDDDDDDDDDDDDDDDDDDDD";
        answers.lock().unwrap().push(list(vec![
            at(A, Some("acme/app")),
            at(B, Some("me/tools")),
            at(C, Some("other/repo")),
            at(D, None),
        ]));
        s.poll().await.unwrap();
        let profile_of = |csid: &str| {
            rows(&db)
                .into_iter()
                .find(|r| r.cloud_session_id.as_deref() == Some(csid))
                .map(|r| r.profile)
        };
        assert_eq!(profile_of(A).as_deref(), Some("work"));
        assert_eq!(profile_of(B).as_deref(), Some("oss"));
        assert_eq!(profile_of(C), None, "out of every scope: not adopted");
        assert_eq!(
            profile_of(D).as_deref(),
            Some("work"),
            "no repository: own profile"
        );
        assert!(served(&served_set, "work") && served(&served_set, "oss"));
        // a scope that no longer covers an adopted row archives it; a Neil-started row stays
        let mine = known(&db, C, "cloud_idle", "abc123");
        s.scopes[1].1 = vec!["me/other".into()];
        s.poll().await.unwrap();
        let b = rows(&db)
            .into_iter()
            .find(|r| r.cloud_session_id.as_deref() == Some(B))
            .unwrap();
        assert!(b.archived_at.is_some());
        assert!(db.get_session(&mine.id).unwrap().archived_at.is_none());
    }

    #[tokio::test]
    async fn temporary_failures_double_the_wait() {
        let (db, clock) = setup();
        let (s, answers, _) = src(&db, &clock);
        answers
            .lock()
            .unwrap()
            .push(Err(CloudHostError::Unavailable(Unavailable::Temporary)));
        assert!(s.poll().await.is_err());
        assert_eq!(s.st().backoff, Some((NOW + FIRST_WAIT, FIRST_WAIT)));
        clock.fetch_add(FIRST_WAIT, Ordering::SeqCst);
        assert!(s.poll().await.unwrap().is_empty());
        assert_eq!(s.st().backoff.unwrap().1, 2 * FIRST_WAIT);
    }

    #[tokio::test]
    async fn old_adopted_rows_at_rest_are_archived() {
        let (db, clock) = setup();
        let (s, answers, _) = src(&db, &clock);
        answers
            .lock()
            .unwrap()
            .push(list(vec![sess(A, "idle", 60)]));
        s.poll().await.unwrap();
        clock.fetch_add(4 * DAY, Ordering::SeqCst);
        // the session left the first pages: not listed any more
        answers.lock().unwrap()[0] = list(vec![]);
        s.poll().await.unwrap();
        assert!(rows(&db)[0].archived_at.is_some());
    }
}
