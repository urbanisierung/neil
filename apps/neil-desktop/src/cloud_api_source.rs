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
    limits::{self, LiveStatus},
};
use neil_orchestrator::handoff::{self, LocalRequest};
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

/// The check on demand (stage-spec §11, I20): wakes the tasks that poll the `cloud_api`
/// sources, so each polls now, not at the end of its wait. One for all logins.
static CHECK_NOW: tokio::sync::Notify = tokio::sync::Notify::const_new();

/// Asks for one check of the cloud list now (the stage's `r` and a window focus gain;
/// the stage reducer lets one through per 30 s). It never blocks and reads nothing: it
/// only wakes the sources' own tasks. A source that is polling at this moment is not
/// woken (its poll is the check), and a source that backs off after a failure keeps
/// its wait ([`CloudApiSource::poll`]).
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub fn check_now() {
    // Track B: `r` also retries a refused list at once (its back-off is 30 min) and asks
    // the local sessions again.
    RETRY.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    crate::agents_source::poke();
    CHECK_NOW.notify_waiters();
}

/// Bumped by [`check_now`]: each source's next poll ignores a refusal's back-off once.
static RETRY: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Back-off after the organization refused the list (enterprise PLAN B2).
const POLICY_WAIT: i64 = 30 * 60;

/// B2: the state of the cloud list the Sessions and Queue heads show for this failure;
/// `None` for one that says nothing about the list (sign-in, provider, a hiccup).
pub fn list_state(e: &CloudHostError, last_ok: i64) -> Option<neil_ui::model::CloudListState> {
    use neil_ui::model::CloudListState as S;
    match e {
        CloudHostError::Unavailable(Unavailable::Policy) => Some(S::Refused {
            reason: "policy".into(),
            as_of: last_ok,
        }),
        CloudHostError::Unavailable(Unavailable::Unsupported) | CloudHostError::NoAnswer => {
            Some(S::Unsupported)
        }
        _ => None,
    }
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
    /// Implicit source: a login that cannot be followed (not signed in, policy, old `claude`)
    /// is said once, then retried later without a word; discovery covers meanwhile.
    pub quiet: bool,
    state: Mutex<St>,
}

#[derive(Default)]
struct St {
    /// No poll before `.0`; `.1` is the last wait.
    backoff: Option<(i64, i64)>,
    /// The last failure reported, so the same one is logged once.
    reported: Option<String>,
    /// The implicit source said once why this login is not followed.
    quiet_said: bool,
    /// Unix time of the last poll that listed the sessions (0: none this run).
    last_ok: i64,
    /// The [`RETRY`] count this source last saw.
    retry_seen: u64,
    /// Last state emitted per row.
    memo: HashMap<SessionId, (&'static str, String)>,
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
            quiet: false,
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
        if let Some(s) = list_state(e, st.last_ok) {
            neil_ui::stage::sessions_head::publish_state(&self.id, s);
        }
        let policy = matches!(e, CloudHostError::Unavailable(Unavailable::Policy));
        let wait = if policy {
            POLICY_WAIT
        } else if user {
            USER_WAIT
        } else {
            st.backoff
                .map_or(FIRST_WAIT, |(_, w)| (w * 2).clamp(FIRST_WAIT, MAX_WAIT))
        };
        st.backoff = Some((now + wait, wait));
        // The implicit source says a login that cannot be followed once per run, whatever
        // the reason turns into; a configured one says each new reason.
        if self.quiet && user {
            if std::mem::replace(&mut st.quiet_said, true) {
                return Ok(vec![]);
            }
        } else if st.reported.as_deref() == Some(why.as_str()) {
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
    ) -> Option<SessionRow> {
        let id = SessionId::new();
        // Service-supplied text: it can carry a pasted secret (the orchestrator redacts too).
        let title = neil_runner::Redactor::default().redact(&if !s.title.is_empty() {
            s.title.clone()
        } else if let Some(b) = &s.branch {
            b.replace("claude/", "")
        } else {
            "cloud session".to_string()
        });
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
        Some(row)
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

    fn live_row(&self, snap: &Snap, cloud_id: &str) -> Option<SessionRow> {
        snap.get(cloud_id)
            .filter(|r| r.archived_at.is_none())
            .cloned()
    }

    /// Database work for one listed session; returns nothing for a row Neil must not touch.
    fn apply_one(&self, snap: &mut Snap, s: &CloudSession, now: i64, out: &mut Vec<NewEvent>) {
        let state = s.state();
        let found = snap.get(&s.id).cloned();
        let (id, current) = match found {
            Some(r) if r.archived_at.is_some() => return,
            // Neil hosts its launcher right now, or it is not a cloud row: not ours.
            Some(r) if r.location != "cloud" || r.status != SessionStatus::Exited => return,
            Some(r) => {
                if s.archived() && cd::is_adopted(&r.prompt_sha) {
                    // archived in the service: gone from Neil's list too
                    let _ = self.db.archive(&r.id, now);
                    snap.archived(&r.id, now);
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
                let Some(row) = self.insert(s, state, profile, now) else {
                    return;
                };
                let id = row.id.clone();
                snap.add(row);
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
        // what the session says it waits for, masked before it is stored or sent anywhere
        let r = neil_runner::Redactor::default();
        let detail = r.redact(&s.status_detail);
        let mut st = self.st();
        let changed = match st.memo.get(&id) {
            Some((m, d)) => *m != state || *d != detail,
            None => current.as_deref() != Some(state) || !detail.is_empty(),
        };
        st.memo.insert(id.clone(), (state, detail.clone()));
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
                    "detail": detail,
                    "recap": r.redact(&s.recap),
                    "pending_action": r.redact(&s.pending_action),
                }),
            });
        }
    }

    /// The real parent of adopted rows (a row Neil started keeps the parent Neil gave it).
    fn apply_parents(&self, snap: &mut Snap, sessions: &[CloudSession]) {
        for (child, parent) in cloud_api::parent_links(sessions) {
            let (Some(c), Some(p)) = (self.live_row(snap, &child), self.live_row(snap, &parent))
            else {
                continue;
            };
            if !cd::is_adopted(&c.prompt_sha)
                || c.parent_id.as_ref() == Some(&p.id)
                || self.is_ancestor(&c.id, &p.id)
            {
                continue;
            }
            if self.db.set_parent(&c.id, Some(&p.id)).is_ok() {
                snap.parent(&c.id, &p.id);
            }
        }
    }

    /// Adopted rows of this login's profiles that are at rest and older than the adopt age, or
    /// whose repository left every scope: archived. Rows Neil started are never archived.
    fn cleanup(&self, snap: &mut Snap, now: i64) {
        let rows: Vec<SessionRow> = snap
            .rows
            .iter()
            .filter(|r| r.archived_at.is_none())
            .cloned()
            .collect();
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
                snap.archived(&r.id, now);
                self.st().memo.remove(&r.id);
            }
        }
    }
}

/// The session table as read once at the start of a poll (archived rows too), by cloud id.
/// Rows the poll inserts, archives or re-parents are patched in, so later steps of the same
/// poll see them without another query.
struct Snap {
    rows: Vec<SessionRow>,
    by_cloud: HashMap<String, usize>,
}

/// `session_X` and `cse_X` name the same session.
fn cloud_key(id: &str) -> &str {
    id.strip_prefix("session_")
        .or_else(|| id.strip_prefix("cse_"))
        .unwrap_or(id)
}

impl Snap {
    fn new(rows: Vec<SessionRow>) -> Self {
        let mut by_cloud = HashMap::new();
        // rows come oldest first, like `find_by_cloud_session_id`'s pick
        for (i, r) in rows.iter().enumerate() {
            if let Some(c) = &r.cloud_session_id {
                by_cloud.entry(cloud_key(c).to_string()).or_insert(i);
            }
        }
        Self { rows, by_cloud }
    }
    fn get(&self, cloud_id: &str) -> Option<&SessionRow> {
        self.by_cloud
            .get(cloud_key(cloud_id))
            .map(|&i| &self.rows[i])
    }
    fn add(&mut self, r: SessionRow) {
        if let Some(c) = &r.cloud_session_id {
            self.by_cloud
                .entry(cloud_key(c).to_string())
                .or_insert(self.rows.len());
        }
        self.rows.push(r);
    }
    fn archived(&mut self, id: &SessionId, now: i64) {
        if let Some(r) = self.rows.iter_mut().find(|r| r.id == *id) {
            r.archived_at = Some(now);
            r.status = SessionStatus::Archived;
        }
    }
    fn parent(&mut self, id: &SessionId, parent: &SessionId) {
        if let Some(r) = self.rows.iter_mut().find(|r| r.id == *id) {
            r.parent_id = Some(parent.clone());
        }
    }
}

impl CloudApiSource {
    /// Everything one listed answer changes in the database (blocking; call off the worker).
    fn apply(&self, list: &CloudList, now: i64) -> Vec<NewEvent> {
        let rows = self
            .db
            .list_sessions(SessionFilter {
                include_archived: true,
                ..SessionFilter::default()
            })
            .unwrap_or_default();
        let mut snap = Snap::new(rows);
        let mut out = vec![];
        for s in &list.sessions {
            self.apply_one(&mut snap, s, now, &mut out);
        }
        self.apply_parents(&mut snap, &list.sessions);
        self.cleanup(&mut snap, now);
        self.record_limits(list, now);
        let profiles: Vec<String> = std::iter::once(&self.profile)
            .chain(&self.serves)
            .cloned()
            .collect();
        crate::routines::record(
            &self.db,
            list.runs.as_ref(),
            &profiles,
            |s| self.route_of(s),
            now,
        );
        out
    }

    /// The login's usage (`get_usage`) and live limit events, stored for this source's profiles.
    /// Errors are ignored: limits are a display aid, never a reason to fail the list.
    fn record_limits(&self, list: &CloudList, now: i64) {
        if list.usage.is_none() && list.live.is_empty() {
            return;
        }
        for p in std::iter::once(&self.profile).chain(&self.serves) {
            let prev = self.db.limits(Some(p)).unwrap_or_default();
            let (rows, spend) = limit_rows(p, list.usage.as_ref(), &list.live, &prev, now);
            for r in &rows {
                let _ = self.db.put_limit(r);
            }
            if let Some(h) = spend {
                let _ = self.db.add_usage_hour(&h);
            }
            if let Some(u) = &list.usage {
                let mut raw = u.clone();
                neil_runner::Redactor::default().redact_json(&mut raw);
                let _ = self.db.put_limit_snapshot(&neil_storage::LimitSnapshot {
                    profile: p.clone(),
                    source: "get_usage".into(),
                    seen_at: now,
                    raw: raw.to_string(),
                });
            }
        }
    }
}

/// Reads one transcript page of a cloud session (blocking: starts one helper). Built from the
/// login's `CloudHostSpec` with `neil_backend::cloud_transcript`.
pub type Transcriber =
    Arc<dyn Fn(&str) -> Result<cloud_api::TranscriptPage, CloudHostError> + Send + Sync>;

// Used by the window's request card (`local_request_hook`); the headless build has no card.
#[cfg_attr(not(any(test, feature = "gui")), allow(dead_code))]
type Cached = (Option<i64>, Option<LocalRequest>);

/// Most sessions whose answer is kept.
const MAX_CACHED: usize = 128;

#[cfg_attr(not(any(test, feature = "gui")), allow(dead_code))]
/// Steps 1-2 of the hand-off: the local request of a `cloud_waiting` session, read when its row
/// is opened or shown in the inbox. One transcript read per session and `last_event_at`; a
/// failed read is kept too, so a card drawn many times a second never polls the service.
pub struct LocalRequests {
    transcriber: Transcriber,
    /// cloud id -> (`last_event_at` read at, the answer)
    cache: Mutex<HashMap<String, Cached>>,
}

#[cfg_attr(not(any(test, feature = "gui")), allow(dead_code))]
impl LocalRequests {
    pub fn new(transcriber: Transcriber) -> Self {
        Self {
            transcriber,
            cache: Mutex::default(),
        }
    }

    /// Blocking (call from `spawn_blocking`). The question is redacted; the command is shown on
    /// the local surface only and is never run by Neil.
    pub fn get(&self, cloud_id: &str, last_event_at: Option<i64>) -> Option<LocalRequest> {
        let lock = || {
            self.cache
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        };
        if let Some((at, r)) = lock().get(cloud_id)
            && *at == last_event_at
        {
            return r.clone();
        }
        let found = (self.transcriber)(cloud_id)
            .ok()
            .and_then(|p| handoff::classify(&p))
            .map(|mut r| {
                r.question = neil_runner::Redactor::default().redact(&r.question);
                r
            });
        let mut c = lock();
        if c.len() >= MAX_CACHED {
            c.clear();
        }
        c.insert(cloud_id.to_string(), (last_event_at, found.clone()));
        found
    }
}

/// The window's `local_request` hook: one [`LocalRequests`] per claude login of `cfg`, each
/// reading with that login's own CLI (Neil reads no token). A profile with no login of its
/// own uses none: no request is shown.
#[cfg(feature = "app-handle")]
pub fn local_request_hook(cfg: &neil_core::config::Config) -> Arc<neil_ui::handle::LocalRequestFn> {
    let readers: Vec<(Vec<String>, LocalRequests)> = crate::source::cloud_api_logins(cfg)
        .into_iter()
        .map(|l| {
            let profiles = std::iter::once(l.profile.clone()).chain(l.serves).collect();
            let spec = l.spec;
            let t: Transcriber = Arc::new(move |id: &str| {
                neil_backend::cloud_transcript(&spec, id, TRANSCRIPT_PAGE)
            });
            (profiles, LocalRequests::new(t))
        })
        .collect();
    Arc::new(move |profile: &str, cloud_id: &str, at: Option<i64>| {
        readers
            .iter()
            .find(|(p, _)| p.iter().any(|x| x == profile))
            .and_then(|(_, r)| r.get(cloud_id, at))
    })
}

/// Entries read per transcript page (the last answer is near the end).
#[cfg(feature = "app-handle")]
const TRANSCRIPT_PAGE: u32 = 50;

/// `usage_hour.model` of the per-hour spend of an enterprise login (`input` = minor units spent
/// in that hour; the other columns stay 0). Feeds `limits::forecast_spend`.
pub const SPEND_MODEL_PREFIX: &str = "spend:";

/// Pure. Limit rows from a `get_usage` body and live events, and the spend added since the last
/// reading as one `usage_hour` row. `prev` is the profile's stored rows: a live event keeps the
/// percentage `get_usage` gave its window, and the spend delta is taken against the last `used`.
pub fn limit_rows(
    profile: &str,
    usage: Option<&serde_json::Value>,
    live: &[LiveStatus],
    prev: &[neil_storage::LimitRow],
    now: i64,
) -> (
    Vec<neil_storage::LimitRow>,
    Option<neil_storage::UsageHourRow>,
) {
    use serde_json::json;
    let mut rows: Vec<neil_storage::LimitRow> = vec![];
    let mut spend_hour = None;
    let row = |window: &str, used_pct, status: &str, resets_at, source: &str, raw: String| {
        neil_storage::LimitRow {
            profile: profile.to_string(),
            window: window.to_string(),
            used_pct,
            status: status.to_string(),
            resets_at,
            source: source.to_string(),
            seen_at: now,
            raw,
        }
    };
    if let Some(v) = usage {
        let u = limits::usage_from_value(v);
        for w in &u.windows {
            let raw = json!({"used_pct": w.used_pct, "resets_at": w.resets_at}).to_string();
            let status = if w.used_pct.is_some_and(|p| p >= 100.0) {
                "rejected"
            } else {
                "unknown"
            };
            rows.push(row(
                w.kind.key(),
                w.used_pct,
                status,
                w.resets_at,
                "get_usage",
                raw,
            ));
        }
        if let Some(sp) = &u.spend {
            let reached = sp.percent.is_some_and(|p| p >= 100.0)
                || u.extra_usage
                    .as_ref()
                    .is_some_and(|e| e.spend_limit_reached == Some(true));
            let used = sp.used.map(|m| m.amount_minor);
            let raw = json!({
                "severity": sp.severity,
                "currency": sp.currency,
                "used_minor": used,
                "limit_minor": sp.limit.map(|m| m.amount_minor),
                "exponent": sp.used.or(sp.limit).map(|m| m.exponent),
            })
            .to_string();
            let status = if reached { "rejected" } else { "unknown" };
            rows.push(row("spend", sp.percent, status, None, "get_usage", raw));
            // spend since the last reading; a lower value is a new billing period
            if let Some(used) = used {
                let last = prev
                    .iter()
                    .find(|r| r.window == "spend")
                    .and_then(|r| serde_json::from_str::<serde_json::Value>(&r.raw).ok())
                    .and_then(|v| v.get("used_minor")?.as_i64());
                let delta = match last {
                    Some(l) if used >= l => used - l,
                    Some(_) => used,
                    // first reading: no history to split, start counting from here
                    None => 0,
                };
                if delta > 0 {
                    spend_hour = Some(neil_storage::UsageHourRow {
                        profile: profile.to_string(),
                        hour: now - now.rem_euclid(3600),
                        model: format!(
                            "{SPEND_MODEL_PREFIX}{}",
                            sp.currency.as_deref().unwrap_or("?")
                        ),
                        input: delta as u64,
                        output: 0,
                        cache_read: 0,
                        cache_write_5m: 0,
                        cache_write_1h: 0,
                        messages: 1,
                    });
                }
            }
        }
    }
    for l in live {
        let window = l.limit_type.as_deref().unwrap_or("unknown");
        if !window.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') || window.len() > 32 {
            continue;
        }
        let used_pct = rows
            .iter()
            .chain(prev)
            .find(|r| r.window == window)
            .and_then(|r| r.used_pct);
        let raw = json!({
            "status": l.status_raw,
            "using_overage": l.using_overage,
            "overage_status": l.overage_status,
            "overage_resets_at": l.overage_resets_at,
        })
        .to_string();
        let status = match l.status {
            limits::LimitStatus::Allowed => "allowed",
            limits::LimitStatus::AllowedWarning => "allowed_warning",
            limits::LimitStatus::Rejected => "rejected",
            limits::LimitStatus::Unknown => "unknown",
        };
        let r = row(
            window,
            used_pct,
            status,
            l.resets_at,
            "rate_limit_event",
            raw,
        );
        rows.retain(|x| x.window != window);
        rows.push(r);
    }
    (rows, spend_hour)
}

#[async_trait]
impl Source for CloudApiSource {
    fn id(&self) -> &str {
        &self.id
    }

    fn on_demand(&self) -> Option<&'static tokio::sync::Notify> {
        Some(&CHECK_NOW)
    }

    async fn poll(&self) -> Result<Vec<NewEvent>, SourceError> {
        let now = (self.now)();
        let asked = RETRY.load(std::sync::atomic::Ordering::Acquire);
        let retry = std::mem::replace(&mut self.st().retry_seen, asked) != asked;
        if !retry && self.st().backoff.is_some_and(|(until, _)| now < until) {
            return Ok(vec![]);
        }
        let (lister, age) = (self.lister.clone(), self.adopt_max_age_secs);
        let listed =
            tokio::task::spawn_blocking(neil_core::task::blocking(move || lister(now, age)))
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
            st.last_ok = now;
        }
        neil_ui::stage::sessions_head::publish_state(&self.id, neil_ui::model::CloudListState::Ok);
        self.set_served(true);
        // Database work: off the async worker, one read of the session table per poll.
        Ok(crate::source::off_worker(|| self.apply(&list, now)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_and_an_old_cli_set_the_list_state() {
        use neil_ui::model::CloudListState as S;
        let p = CloudHostError::Unavailable(Unavailable::Policy);
        assert_eq!(
            list_state(&p, 7),
            Some(S::Refused {
                reason: "policy".into(),
                as_of: 7
            })
        );
        assert_eq!(
            list_state(&CloudHostError::NoAnswer, 0),
            Some(S::Unsupported)
        );
        let t = CloudHostError::Unavailable(Unavailable::Temporary);
        assert_eq!(list_state(&t, 0), None);
    }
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
        // after the wait (30 min for a refusal, enterprise PLAN B2), the same reason is not
        // said again
        clock.fetch_add(USER_WAIT + 1, Ordering::SeqCst);
        assert!(
            s.poll().await.unwrap().is_empty(),
            "still inside the policy wait"
        );
        clock.fetch_add(POLICY_WAIT, Ordering::SeqCst);
        assert!(s.poll().await.unwrap().is_empty());
        // it works again
        answers.lock().unwrap()[0] = list(vec![sess(A, "idle", 60)]);
        clock.fetch_add(POLICY_WAIT + 1, Ordering::SeqCst);
        assert_eq!(s.poll().await.unwrap().len(), 2);
        assert!(served(&served_set, "work"));
    }

    #[tokio::test]
    async fn implicit_source_says_not_signed_in_once_and_waits() {
        let (db, clock) = setup();
        let (mut s, answers, served_set) = src(&db, &clock);
        s.quiet = true;
        answers
            .lock()
            .unwrap()
            .push(Err(CloudHostError::Unavailable(Unavailable::NotSignedIn)));
        // said once (improve 8.3), so "no cloud sessions" has a visible reason
        let e = s.poll().await.unwrap_err().to_string();
        assert!(e.contains("Not signed in"), "{e}");
        assert!(!served(&served_set, "work"));
        // inside the wait no second check runs
        assert!(s.poll().await.unwrap().is_empty());
        // after the wait: checked again, not said again, whatever the reason is now
        clock.fetch_add(USER_WAIT + 1, Ordering::SeqCst);
        assert!(s.poll().await.unwrap().is_empty());
        answers.lock().unwrap()[0] = Err(CloudHostError::Unavailable(Unavailable::Policy));
        clock.fetch_add(USER_WAIT + 1, Ordering::SeqCst);
        assert!(s.poll().await.unwrap().is_empty());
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

    #[test]
    fn limit_rows_enterprise_spend_and_live() {
        let usage = serde_json::json!({
            "rate_limits_available": true,
            "rate_limits": {
                "five_hour": null,
                "spend": {"percent": 42.5, "severity": "low",
                    "used": {"amount_minor": 4250, "exponent": 2, "currency": "USD"},
                    "limit": {"amount_minor": 10000, "exponent": 2}}
            }
        });
        let t = 1_796_382_123;
        let (rows, h) = limit_rows("work", Some(&usage), &[], &[], t);
        assert_eq!(rows.len(), 1);
        assert_eq!(
            (rows[0].window.as_str(), rows[0].used_pct),
            ("spend", Some(42.5))
        );
        assert!(h.is_none(), "first reading has no delta");
        // later reading: 1.00 USD more, counted in the hour it was seen
        let mut u2 = usage.clone();
        u2["rate_limits"]["spend"]["used"]["amount_minor"] = 4350.into();
        let (_, h) = limit_rows("work", Some(&u2), &[], &rows, t + 600);
        let h = h.unwrap();
        assert_eq!((h.input, h.model.as_str()), (100, "spend:USD"));
        assert_eq!(h.hour % 3600, 0);
        // a live event keeps the window's percentage and sets the status
        let live = limits::parse_rate_limit_event(
            r#"{"type":"rate_limit_event","rate_limit_info":{"status":"rejected","rateLimitType":"spend","resetsAt":1796385600}}"#,
        )
        .unwrap();
        let (rows2, _) = limit_rows("work", None, &[live], &rows, t);
        assert_eq!(rows2.len(), 1);
        assert_eq!(rows2[0].status, "rejected");
        assert_eq!(rows2[0].used_pct, Some(42.5));
        assert_eq!(rows2[0].source, "rate_limit_event");
    }

    #[tokio::test]
    async fn poll_stores_usage_for_every_profile_of_the_login() {
        let (db, clock) = setup();
        let mut l = list(vec![sess(A, "running", 60)]);
        if let Ok(l) = &mut l {
            l.usage = Some(serde_json::json!({"rate_limits": {
                "five_hour": {"utilization": 62.0, "resets_at": 1796385600}}}));
        }
        let (mut src, answers, _) = src(&db, &clock);
        answers.lock().unwrap().push(l);
        src.serves = vec!["home".into()];
        src.poll().await.unwrap();
        for p in ["work", "home"] {
            let rows = db.limits(Some(p)).unwrap();
            assert_eq!(rows.len(), 1, "{p}");
            assert_eq!(rows[0].used_pct, Some(62.0));
            assert!(db.limit_snapshot(p, "get_usage").unwrap().is_some());
        }
    }

    #[test]
    fn local_requests_read_once_per_state() {
        let calls = Arc::new(AtomicI64::new(0));
        let c = calls.clone();
        let lr = LocalRequests::new(Arc::new(move |_id: &str| {
            c.fetch_add(1, Ordering::SeqCst);
            Ok(cloud_api::TranscriptPage {
                entries: vec![cloud_api::TranscriptEntry {
                    kind: "assistant".into(),
                    text: "Run on your machine with ghp_0123456789abcdefghijABCDEFGHIJ012345:\n```sh\nnpm login\n```".into(),
                    ..Default::default()
                }],
                next_cursor: None,
            })
        }));
        let r = lr.get(A, Some(1)).unwrap();
        assert_eq!(r.command, "npm login");
        assert!(!r.question.contains("ghp_0123456789"));
        assert!(lr.get(A, Some(1)).is_some());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        lr.get(A, Some(2));
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        // a failed read is kept as well
        let lr = LocalRequests::new(Arc::new(|_: &str| Err(CloudHostError::NoAnswer)));
        assert!(lr.get(A, None).is_none() && lr.get(A, None).is_none());
    }

    #[tokio::test]
    async fn status_event_carries_redacted_detail() {
        let (db, clock) = setup();
        let mut s = sess(A, "requires_action", 60);
        s.status_detail = "needs token ghp_0123456789abcdefghijABCDEFGHIJ012345".into();
        let (src, answers, _) = src(&db, &clock);
        answers.lock().unwrap().push(list(vec![s]));
        let ev = src.poll().await.unwrap();
        let st = ev
            .iter()
            .find(|e| e.kind == "session.cloud_status")
            .unwrap();
        let d = st.data["detail"].as_str().unwrap();
        assert!(d.starts_with("needs token") && !d.contains("ghp_0123456789"));
        // same state and detail: no new event
        clock.fetch_add(120, Ordering::SeqCst);
        let ev = src.poll().await.unwrap();
        assert!(!ev.iter().any(|e| e.kind == "session.cloud_status"));
    }

    #[tokio::test]
    async fn adopted_title_is_redacted_before_it_is_stored() {
        let (db, clock) = setup();
        let mut s = sess(A, "running", 60);
        s.title = "fix with token ghp_0123456789abcdefghijABCDEFGHIJ012345".into();
        let (src, answers, _) = src(&db, &clock);
        answers.lock().unwrap().push(list(vec![s]));
        src.poll().await.unwrap();
        let r = &rows(&db)[0];
        assert!(r.title.starts_with("fix with token"), "{}", r.title);
        assert!(!r.title.contains("ghp_0123456789"), "{}", r.title);
    }

    /// Bench (plan 5.7): `apply` of a 2000-session answer that Neil already knows. Run:
    /// `cargo test -p neil-desktop --release apply_at_2000 -- --ignored --nocapture`
    #[test]
    #[ignore = "bench"]
    fn apply_at_2000() {
        let (db, clock) = setup();
        let (s, _, _) = src(&db, &clock);
        let ids: Vec<String> = (0..2000)
            .map(|i| format!("session_01{:0>22}", format!("A{i}")))
            .collect();
        for id in &ids {
            known(&db, id, "cloud_busy", cd::ADOPTED_MARK);
        }
        let l = CloudList {
            sessions: ids.iter().map(|i| sess(i, "running", 60)).collect(),
            ..Default::default()
        };
        let mut v: Vec<std::time::Duration> = (0..7)
            .map(|_| {
                let t = std::time::Instant::now();
                std::hint::black_box(s.apply(&l, NOW));
                t.elapsed()
            })
            .collect();
        v.sort();
        println!("apply @2000 known sessions: median {:?}", v[3]);
        assert!(
            v[3] < std::time::Duration::from_millis(APPLY_BUDGET_MS),
            "{:?}",
            v[3]
        );
    }
    const APPLY_BUDGET_MS: u64 = 10;
}
