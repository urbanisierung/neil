//! Cloud sessions after create. A real `claude --cloud "<task>"` (2.1.x) prints
//!
//! ```text
//! Created cloud session: <title>
//! View: https://claude.ai/code/session_…?from=cli&m=0
//! Resume with: claude --teleport session_…
//! ```
//!
//! and exits 0 at once: the session keeps running on claude.ai. That exit is not "done": the
//! session goes to the state `in_cloud` (event `session.in_cloud`); its result comes back as a
//! pull request found by the desktop app's GitHub source (`gh pr list --search <id>`).
//!
//! Following it from Neil:
//! * [`CloudFollow::Attach`]: `claude --cloud <id>`. Account-gated: claude answers
//!   "Attaching to an existing cloud session is not enabled for your account." Neil records
//!   that per profile (event `session.cloud_attach_unavailable`), never retries, and stops
//!   offering Attach for that profile.
//! * [`CloudFollow::Teleport`]: `claude --teleport <id>` in the session's checkout pulls the
//!   conversation and branch to this machine; from then on the work is local.
//!
//! Only an id that passes [`neil_core::claude_ai::valid_session_id`] is ever passed to claude.
//! Nothing here reads a secret or needs one: claude uses the profile's own login.
use crate::orchestrator::{OrchError, Orchestrator, lock};
use neil_backend::{LaunchExtras, PtySize, SpawnSpec};
use neil_core::{ConfigError, EnvId, Location, SessionId};
use neil_storage::{SessionRow, SessionStatus};
use serde_json::json;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloudFollow {
    /// `claude --cloud <id>`: watch / steer the cloud session live from Neil.
    Attach,
    /// `claude --teleport <id>`: continue the session locally in its checkout.
    Teleport,
    /// `claude --from-pr <n>`: continue the session's pull request locally (enterprise PLAN
    /// C2); the same checkout rules as `Teleport`.
    FromPr(u32),
}

/// One end of a link: other id, kind, created at, and whether this end is the child.
pub type LinkEnd = (String, String, i64, bool);

impl CloudFollow {
    fn event(self) -> &'static str {
        match self {
            Self::Attach => "session.cloud_attached",
            Self::Teleport => "session.teleported",
            Self::FromPr(_) => "session.from_pr",
        }
    }

    /// Continues the work on this machine (the session becomes local).
    fn local(self) -> bool {
        !matches!(self, Self::Attach)
    }
}

/// What claude prints when attaching is not enabled for the account (real capture).
pub const ATTACH_UNAVAILABLE: &str = "not enabled for your account";

/// Longest wait for the reply of one message to a cloud session (a whole turn runs).
pub const CLOUD_SEND_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(600);

/// Why a session has no checkout to work in, in words for a toast.
pub(crate) fn no_checkout_why(row: &SessionRow) -> String {
    match row.repo.as_deref().filter(|r| !r.is_empty()) {
        Some(r) => {
            format!("No checkout of {r} known: add it under Settings → Repositories (slug + path)")
        }
        None => "Neil knows no repository of this session, so no checkout".into(),
    }
}

/// The session's claude.ai id when it can be followed: a cloud session with a valid id.
pub(crate) fn followable_id(r: &SessionRow) -> Result<String, String> {
    if r.location != "cloud" {
        return Err("only cloud sessions can be attached or teleported".into());
    }
    match r.cloud_session_id.as_deref() {
        Some(c) if neil_core::claude_ai::valid_session_id(c) => Ok(c.to_string()),
        Some(_) => Err("its stored claude.ai session id is malformed".into()),
        None => Err("claude never printed the session's claude.ai id".into()),
    }
}

impl Orchestrator {
    /// The checkout of a session found on claude.ai, resolved on a blocking thread.
    async fn checkout_of_row(&self, row: &SessionRow) -> Option<std::path::PathBuf> {
        let (ctx, row) = (self.checkout_ctx(), row.clone());
        tokio::task::spawn_blocking(move || ctx.row(&row))
            .await
            .ok()
            .flatten()
    }

    /// Start a local claude that follows cloud session `id` (see [`CloudFollow`]) in the same
    /// session view. Refused while the session is queued or running, for local sessions, and
    /// when no valid claude.ai id was seen.
    pub async fn follow_cloud(&self, id: &SessionId, how: CloudFollow) -> Result<(), OrchError> {
        if let Some(reason) = self.safe_mode() {
            return Err(OrchError::SafeMode(reason));
        }
        self.wait_recovered().await?;
        let row = self.d.db.get_session(id)?;
        let csid = followable_id(&row).map_err(OrchError::NotResumable)?;
        if how == CloudFollow::Attach && self.attach_unavailable(&row.profile) {
            return Err(OrchError::NotResumable(attach_unavailable_msg()));
        }
        let from = row.status;
        if !matches!(
            from,
            SessionStatus::Exited | SessionStatus::Failed | SessionStatus::Terminated
        ) || lock(&self.live).contains_key(id)
            || lock(&self.queue).contains(id)
        {
            return Err(OrchError::Active(id.clone()));
        }
        let cfg_arc = self.cfg();
        let cfg = &*cfg_arc;
        let profile = neil_core::config::profile(cfg, &row.profile)
            .ok_or_else(|| ConfigError::invalid("profile", format!("unknown {:?}", row.profile)))?;
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        // The checkout the session started in, re-validated against the profile's roots.
        let mut checkout = row.work_dir.as_deref().and_then(|d| {
            let roots = neil_core::local::local_roots(&profile.work_dirs, home.as_deref());
            neil_core::local::resolve_local_dir(std::path::Path::new(d), &roots, home.as_deref())
                .ok()
        });
        // A session found on claude.ai has no working directory: its repository's checkout
        // (`[[repos]]`, a clone under the work folders, one Neil cloned), off this thread.
        if checkout.is_none() && how != CloudFollow::Attach {
            checkout = self.checkout_of_row(&row).await;
        }
        let env: EnvId = row.env_id.parse()?;
        let cloud_env_id = neil_core::config::environment(cfg, env.as_str())
            .map(|e| e.cloud_env_id.clone())
            .ok_or_else(|| ConfigError::invalid("environment", format!("unknown {env}")))?;
        let (location, prompt, args) = match how {
            // CloudCliBackend passes the prompt right after `--cloud`: here the id.
            CloudFollow::Attach => (Location::Cloud, csid.clone(), vec![]),
            CloudFollow::Teleport | CloudFollow::FromPr(_) => {
                if checkout.is_none() {
                    return Err(OrchError::NotResumable(no_checkout_why(&row)));
                }
                // Plain `--teleport <id>` (verified on a real account); the local copy's own
                // id is read from its transcript afterwards (`find_teleported`).
                let args = match how {
                    CloudFollow::FromPr(n) => vec!["--from-pr".to_string(), n.to_string()],
                    _ => vec!["--teleport".to_string(), csid.clone()],
                };
                (Location::Local, String::new(), args)
            }
        };
        // Never Neil's own cwd: attach falls back to the profile's folder, as at create.
        let dir = match how {
            CloudFollow::Attach => checkout.or_else(|| profile.work_dir(home.as_deref())),
            // A checkout with uncommitted work is left alone: a worktree under Neil's data
            // dir takes the branch instead (never a stash or a reset).
            _ => match checkout {
                Some(c) => {
                    let data =
                        neil_core::config::expand_home(&cfg.global.data_dir, home.as_deref());
                    let wt = worktree_path(&data, row.repo.as_deref(), &csid);
                    // The session's branch known: the folder is put on it (a worktree when
                    // the checkout has work of its own). Else as before.
                    let dir = match self.session_branch(id) {
                        Some(b) => self.on_branch(c, wt, b).await,
                        None => work_here(c, wt).await,
                    };
                    Some(dir.map_err(OrchError::NotResumable)?)
                }
                None => None,
            },
        };
        let agent = neil_core::Agent::Claude;
        self.d.db.update_status(id, from, SessionStatus::Queued)?;
        if how.local() {
            // From here the work is local: a restart must not re-attach to the cloud copy.
            self.d.db.set_location(id, Location::Local.as_str())?;
            if let Some(d) = &dir {
                let config =
                    claude_config_dir(&profile.launch_env(home.as_deref()), home.as_deref());
                if let Some(project) = config.and_then(|c| project_dir(&c, d)) {
                    lock(&self.teleports).insert(
                        id.clone(),
                        Teleport {
                            project,
                            since: std::time::SystemTime::now(),
                        },
                    );
                }
            }
        }
        self.d
            .db
            .set_resume_state(id, neil_storage::ResumeState::None, "")?;
        lock(&self.queue).push(
            id.clone(),
            SpawnSpec {
                session_id: id.clone(),
                env,
                cloud_env_id,
                prompt,
                cwd: dir,
                size: PtySize {
                    rows: 40,
                    cols: 120,
                },
                agent_bin: profile.agent_bin(cfg, agent).to_string(),
                agent,
                profile_env: profile.launch_env(home.as_deref()),
                profile: row.profile.clone(),
                extra: LaunchExtras {
                    args,
                    ..Default::default()
                },
                location,
                permission_mode: profile.permission_mode(),
                granted_env: profile.local_env.clone(),
            },
        );
        if how.local() {
            // C1: Neil's own link row (its database only).
            let (other, kind) = match how {
                CloudFollow::FromPr(n) => (format!("pr:{n}"), "from_pr"),
                _ => (csid_of(&row), "teleport"),
            };
            let now = self.d.clock.now();
            self.dbw(id, self.d.db.add_link(id.as_str(), &other, kind, now));
        }
        self.emit(id, how.event(), json!({})).await;
        self.start_ready_now().await;
        Ok(())
    }

    /// The branch of session `id` as Neil last saw it: what a local session's folder was on
    /// when it started (`session.branch`), or what discovery found the cloud session on.
    pub(crate) fn session_branch(&self, id: &SessionId) -> Option<String> {
        let evs = self.d.db.events_since(id, 0).ok()?;
        evs.iter()
            .rev()
            .filter(|e| e.kind == "session.branch" || e.kind == "session.discovered")
            .find_map(|e| e.data.get("branch")?.as_str().map(str::to_string))
            .filter(|b| branch_ok(b))
    }

    /// [`crate::branch_here::on_branch`] off the async threads.
    pub(crate) async fn on_branch(
        &self,
        dir: std::path::PathBuf,
        wt: std::path::PathBuf,
        branch: String,
    ) -> Result<std::path::PathBuf, String> {
        tokio::task::spawn_blocking(move || crate::branch_here::on_branch(&dir, &wt, &branch))
            .await
            .map_err(|e| e.to_string())?
    }

    /// Send one message to cloud session `id` and return claude's reply:
    /// `claude -p "<message>" --cloud <claude.ai id>` with the profile's login, off the
    /// caller's thread. claude refuses `--cloud <id>` without `-p`, so this is how Neil
    /// "attaches". Allowed whatever the session's local state: the cloud copy runs on.
    pub async fn send_cloud(&self, id: &SessionId, message: &str) -> Result<String, OrchError> {
        let row = self.d.db.get_session(id)?;
        let csid = followable_id(&row).map_err(OrchError::NotResumable)?;
        if self.attach_unavailable(&row.profile) {
            return Err(OrchError::NotResumable(attach_unavailable_msg()));
        }
        let cfg_arc = self.cfg();
        let cfg = &*cfg_arc;
        let profile = neil_core::config::profile(cfg, &row.profile)
            .ok_or_else(|| ConfigError::invalid("profile", format!("unknown {:?}", row.profile)))?;
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        let roots = neil_core::local::local_roots(&profile.work_dirs, home.as_deref());
        let cwd = row
            .work_dir
            .as_deref()
            .and_then(|d| {
                neil_core::local::resolve_local_dir(
                    std::path::Path::new(d),
                    &roots,
                    home.as_deref(),
                )
                .ok()
            })
            .or_else(|| profile.work_dir(home.as_deref()));
        let spec = neil_backend::CloudSendSpec {
            program: profile.agent_bin(cfg, neil_core::Agent::Claude).to_string(),
            profile_env: profile.launch_env(home.as_deref()),
            cwd,
            timeout: CLOUD_SEND_TIMEOUT,
        };
        let msg = message.to_string();
        let res = tokio::task::spawn_blocking(move || neil_backend::cloud_send(&spec, &csid, &msg))
            .await
            .map_err(|e| OrchError::NotResumable(e.to_string()))?;
        match res {
            Ok(reply) => {
                self.emit(id, "session.cloud_sent", json!({"reply_len": reply.len()}))
                    .await;
                Ok(reply)
            }
            Err(e) => {
                let why = e.to_string();
                if why.contains(ATTACH_UNAVAILABLE) {
                    self.emit(
                        id,
                        "session.cloud_attach_unavailable",
                        json!({"profile": row.profile, "reason": attach_unavailable_msg()}),
                    )
                    .await;
                }
                Err(OrchError::NotResumable(why))
            }
        }
    }

    /// A fresh local `claude` next to cloud session `id`, in a new worktree on a new local
    /// branch `neil/<short id>-<n>` cut from `origin/<branch>` of the session's checkout.
    /// Never touches the cloud session or the checkout's files; nothing is pushed. A failed
    /// start leaves nothing behind (worktree and branch removed). Returns the new session.
    pub async fn alongside(&self, id: &SessionId, branch: &str) -> Result<SessionId, OrchError> {
        if let Some(reason) = self.safe_mode() {
            return Err(OrchError::SafeMode(reason));
        }
        self.wait_recovered().await?;
        let row = self.d.db.get_session(id)?;
        let csid = followable_id(&row).map_err(OrchError::NotResumable)?;
        if !branch_ok(branch) {
            return Err(OrchError::NotResumable(
                "the session's branch name is not safe to use".into(),
            ));
        }
        let cfg_arc = self.cfg();
        let cfg = &*cfg_arc;
        let profile = neil_core::config::profile(cfg, &row.profile)
            .ok_or_else(|| ConfigError::invalid("profile", format!("unknown {:?}", row.profile)))?;
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        let roots = neil_core::local::local_roots(&profile.work_dirs, home.as_deref());
        let stored = row.work_dir.as_deref().and_then(|d| {
            neil_core::local::resolve_local_dir(std::path::Path::new(d), &roots, home.as_deref())
                .ok()
        });
        let checkout = match stored {
            Some(c) => c,
            None => self
                .checkout_of_row(&row)
                .await
                .ok_or_else(|| OrchError::NotResumable(no_checkout_why(&row)))?,
        };
        let data = neil_core::config::expand_home(&cfg.global.data_dir, home.as_deref());
        let (repo, short) = (row.repo.clone(), short_id(&csid));
        let br = branch.to_string();
        let co = checkout.clone();
        let (wt, local_branch) = tokio::task::spawn_blocking(move || {
            make_alongside(&co, &data, repo.as_deref(), &short, &br)
        })
        .await
        .map_err(|e| OrchError::NotResumable(e.to_string()))?
        .map_err(OrchError::NotResumable)?;
        let undo = |why: String| {
            let (co, wt, b) = (checkout.clone(), wt.clone(), local_branch.clone());
            async move {
                let _ = tokio::task::spawn_blocking(move || remove_alongside(&co, &wt, &b)).await;
                OrchError::NotResumable(why)
            }
        };
        let req = crate::SpawnRequest {
            repo: row.repo.as_deref().and_then(|r| r.parse().ok()),
            // The cloud row's environment is not a local one: the repository's or the
            // profile's default local environment (`spawn` picks it).
            env: None,
            task: String::new(),
            title: Some(format!("{} (local)", row.title)),
            profile: Some(row.profile.clone()),
            location: Some(Location::Local),
            dir: Some(wt.clone()),
            agent: Some(neil_core::Agent::Claude),
            extra_root: Some(wt.clone()),
            ..Default::default()
        };
        let new = match self.spawn(req).await {
            Ok(n) => n,
            Err(e) => return Err(undo(e.to_string()).await),
        };
        // The person asked for this session now: it does not wait for a free slot.
        self.start_now(&new).await;
        if let Some(why) = self.take_start_failure(&new) {
            return Err(undo(format!("claude could not start: {why}")).await);
        }
        let now = self.d.clock.now();
        self.dbw(
            &new,
            self.d
                .db
                .add_link(new.as_str(), id.as_str(), "alongside", now),
        );
        self.emit(
            &new,
            "session.alongside",
            json!({"branch": local_branch, "from": csid}),
        )
        .await;
        Ok(new)
    }

    /// Every link row by session, both ways: a link to another Neil session shows on it too.
    /// The last flag is true on the side that was started from the other one (the child).
    pub fn links_all(&self) -> std::collections::BTreeMap<SessionId, Vec<LinkEnd>> {
        let mut out: std::collections::BTreeMap<SessionId, Vec<LinkEnd>> = Default::default();
        for l in self.d.db.links_all().unwrap_or_default() {
            if let Ok(a) = l.local_session_id.parse::<SessionId>() {
                (out.entry(a).or_default()).push((
                    l.other_id.clone(),
                    l.kind.clone(),
                    l.created_at,
                    true,
                ));
            }
            if let Ok(b) = l.other_id.parse::<SessionId>() {
                (out.entry(b).or_default()).push((l.local_session_id, l.kind, l.created_at, false));
            }
        }
        out
    }

    /// PR links already recorded for `id` (a re-attach replays the transcript: no duplicates).
    pub(crate) fn recorded_pr_urls(&self, id: &SessionId) -> std::collections::HashSet<String> {
        self.d
            .db
            .events_since(id, 0)
            .unwrap_or_default()
            .into_iter()
            .filter(|e| e.kind == "session.pr_url")
            .filter_map(|e| e.data.get("url")?.as_str().map(str::to_string))
            .collect()
    }

    /// Profiles whose account cannot attach to an existing cloud session (from the events).
    pub fn attach_unavailable_profiles(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .d
            .db
            .recent_events(&["session.cloud_attach_unavailable"], 10_000)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|e| e.data.get("profile")?.as_str().map(str::to_string))
            .collect();
        v.sort();
        v.dedup();
        v
    }

    pub fn attach_unavailable(&self, profile: &str) -> bool {
        self.attach_unavailable_profiles()
            .iter()
            .any(|p| p == profile)
    }

    /// After the local claude of a cloud session exited. Returns true when the exit is not
    /// an end: the session runs on in the cloud (create printed its id and exited 0, or an
    /// attach was refused for the account).
    pub(crate) async fn after_cloud_exit(
        &self,
        id: &SessionId,
        code: Option<i32>,
        terminating: bool,
        screen: &str,
    ) -> bool {
        let Ok(row) = self.d.db.get_session(id) else {
            return false;
        };
        if terminating || followable_id(&row).is_err() {
            return false;
        }
        let refused = screen.contains(ATTACH_UNAVAILABLE);
        if refused && !self.attach_unavailable(&row.profile) {
            self.emit(
                id,
                "session.cloud_attach_unavailable",
                json!({"profile": row.profile, "reason": attach_unavailable_msg()}),
            )
            .await;
        }
        if code == Some(0) || refused {
            let url = row
                .cloud_session_id
                .as_deref()
                .and_then(neil_core::claude_ai::session_url);
            self.emit(id, "session.in_cloud", json!({"url": url})).await;
            return true;
        }
        false
    }
}

fn csid_of(r: &SessionRow) -> String {
    r.cloud_session_id.clone().unwrap_or_default()
}

/// Where a teleport goes when the checkout has uncommitted work:
/// `<data dir>/worktrees/<repo name>/<claude.ai id>`.
pub fn worktree_path(data: &std::path::Path, repo: Option<&str>, csid: &str) -> std::path::PathBuf {
    let name = repo
        .and_then(|r| r.rsplit('/').next())
        .filter(|n| !n.is_empty() && !n.starts_with('.'))
        .unwrap_or("repo");
    let safe = |s: &str| -> String {
        s.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '-'
                }
            })
            .collect()
    };
    data.join("worktrees").join(safe(name)).join(safe(csid))
}

/// The git calls of a teleport: read the status, add a detached worktree. Nothing else (no
/// stash, no reset, no checkout of the person's folder).
const GIT_STATUS: [&str; 3] = ["status", "--porcelain", "--untracked-files=no"];
const GIT_WORKTREE_ADD: [&str; 3] = ["worktree", "add", "--detach"];
const GIT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

/// The folder a teleport works in: `checkout` when it has no uncommitted change, else the
/// worktree `wt` (made once, then reused). Off the async threads, bounded by [`GIT_TIMEOUT`].
async fn work_here(
    checkout: std::path::PathBuf,
    wt: std::path::PathBuf,
) -> Result<std::path::PathBuf, String> {
    let run = move || -> Result<std::path::PathBuf, String> {
        // Not a git checkout (or git missing): claude says what it needs, Neil changes nothing.
        let Ok(status) = git(&checkout, &GIT_STATUS, None) else {
            return Ok(checkout);
        };
        if status.trim().is_empty() {
            return Ok(checkout);
        }
        if wt.is_dir() {
            return Ok(wt);
        }
        if let Some(p) = wt.parent() {
            neil_storage::private_data_dir(p).map_err(|e| e.to_string())?;
        }
        git(&checkout, &GIT_WORKTREE_ADD, Some(&wt))?;
        Ok(wt)
    };
    tokio::task::spawn_blocking(run)
        .await
        .map_err(|e| e.to_string())?
}

/// `git -C <dir> <args> [path]` with a deadline; stdout on success.
fn git(
    dir: &std::path::Path,
    args: &[&str],
    path: Option<&std::path::Path>,
) -> Result<String, String> {
    let mut c = std::process::Command::new("git");
    c.arg("-C").arg(dir).args(args);
    if let Some(p) = path {
        c.arg(p);
    }
    let mut child = c
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("git: {e}"))?;
    let start = std::time::Instant::now();
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(st) if st.success() => {
                let mut out = String::new();
                if let Some(mut o) = child.stdout.take() {
                    let _ = std::io::Read::read_to_string(&mut o, &mut out);
                }
                return Ok(out);
            }
            Some(_) => return Err(format!("git {} failed in {}", args[0], dir.display())),
            None if start.elapsed() > GIT_TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("git {} took too long", args[0]));
            }
            None => std::thread::sleep(std::time::Duration::from_millis(25)),
        }
    }
}

/// The last 8 characters of the claude.ai id (the front of an id is its time, shared).
pub fn short_id(csid: &str) -> String {
    let t = csid.strip_prefix("session_").unwrap_or(csid);
    let n = t.chars().count();
    t.chars().skip(n.saturating_sub(8)).collect()
}

/// A branch name safe to hand to git as a ref and to build a path from.
pub(crate) fn branch_ok(b: &str) -> bool {
    !b.is_empty()
        && b.len() <= 200
        && !b.starts_with(['-', '/', '.'])
        && !b.ends_with(['/', '.'])
        && !b.contains("..")
        && !b.contains("//")
        && !b.ends_with(".lock")
        && b.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._/-".contains(c))
}

/// The local branch and worktree of the `n`th local session next to a cloud session.
pub fn alongside_names(
    data: &std::path::Path,
    repo: Option<&str>,
    short: &str,
    n: u32,
) -> (String, std::path::PathBuf) {
    (
        format!("neil/{short}-{n}"),
        worktree_path(data, repo, &format!("{short}-{n}")),
    )
}

pub(crate) const GIT_FETCH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

/// `git -C <dir> <args>` with a deadline; stdout on success, the first line of stderr on
/// failure. Never prompts.
pub(crate) fn git_run(
    dir: &std::path::Path,
    args: &[&str],
    timeout: std::time::Duration,
) -> Result<String, String> {
    let mut child = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("git: {e}"))?;
    let start = std::time::Instant::now();
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(st) => {
                let read = |o: Option<&mut dyn std::io::Read>| {
                    let mut s = String::new();
                    if let Some(o) = o {
                        let _ = o.read_to_string(&mut s);
                    }
                    s
                };
                let out = read(child.stdout.as_mut().map(|o| o as &mut dyn std::io::Read));
                if st.success() {
                    return Ok(out);
                }
                let err = read(child.stderr.as_mut().map(|o| o as &mut dyn std::io::Read));
                let why = err.lines().next().unwrap_or("").trim();
                return Err(format!("git {} failed: {why}", args[0]));
            }
            None if start.elapsed() > timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("git {} took too long", args[0]));
            }
            None => std::thread::sleep(std::time::Duration::from_millis(25)),
        }
    }
}

/// Fetch `branch`, then add a worktree on a new branch `neil/<short>-<n>` (the first free
/// `n`) cut from `origin/<branch>`. Only `fetch`, `show-ref` and `worktree add -b`: no push,
/// stash, reset or checkout, and the checkout's own files are not touched.
fn make_alongside(
    checkout: &std::path::Path,
    data: &std::path::Path,
    repo: Option<&str>,
    short: &str,
    branch: &str,
) -> Result<(std::path::PathBuf, String), String> {
    git_run(checkout, &["fetch", "origin", branch], GIT_FETCH_TIMEOUT)?;
    let start = format!("origin/{branch}");
    for n in 1..=999u32 {
        let (name, wt) = alongside_names(data, repo, short, n);
        let taken = wt.exists()
            || git_run(
                checkout,
                &[
                    "show-ref",
                    "--verify",
                    "--quiet",
                    &format!("refs/heads/{name}"),
                ],
                GIT_TIMEOUT,
            )
            .is_ok();
        if taken {
            continue;
        }
        if let Some(p) = wt.parent() {
            neil_storage::private_data_dir(p).map_err(|e| e.to_string())?;
        }
        let w = wt.to_string_lossy().into_owned();
        git_run(
            checkout,
            &["worktree", "add", "--no-track", "-b", &name, &w, &start],
            GIT_FETCH_TIMEOUT,
        )?;
        return Ok((wt, name));
    }
    Err("too many local sessions next to this one".into())
}

/// Takes back [`make_alongside`] (only the worktree and branch it made).
fn remove_alongside(checkout: &std::path::Path, wt: &std::path::Path, branch: &str) {
    let w = wt.to_string_lossy().into_owned();
    let _ = git_run(
        checkout,
        &["worktree", "remove", "--force", &w],
        GIT_TIMEOUT,
    );
    let _ = git_run(checkout, &["branch", "-D", branch], GIT_TIMEOUT);
}

fn attach_unavailable_msg() -> String {
    "attaching to an existing cloud session is not enabled for this account; open it on \
     claude.ai or teleport it"
        .into()
}

/// Where claude keeps a teleported session's local transcript (checked against 2.1.335).
#[derive(Clone)]
pub(crate) struct Teleport {
    /// `<claude config dir>/projects/<cwd with every non-alphanumeric as '-'>`.
    project: std::path::PathBuf,
    /// Spawn time: the transcript is a `.jsonl` written after it.
    since: std::time::SystemTime,
}

/// File times can lag the wall clock a little (coarse kernel clock).
const MTIME_SLACK: std::time::Duration = std::time::Duration::from_millis(500);

/// How long to look for a teleported session's transcript.
const TELEPORT_LOOKUP: std::time::Duration = std::time::Duration::from_secs(600);

/// `CLAUDE_CONFIG_DIR` of the profile, else `<HOME>/.claude` (profile `HOME` first).
fn claude_config_dir(
    env: &[(String, String)],
    home: Option<&std::path::Path>,
) -> Option<std::path::PathBuf> {
    let get = |k: &str| {
        env.iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| std::path::PathBuf::from(v))
    };
    get("CLAUDE_CONFIG_DIR").or_else(|| {
        get("HOME")
            .or_else(|| home.map(Into::into))
            .map(|h| h.join(".claude"))
    })
}

/// claude's project folder for `cwd`: every character but `[A-Za-z0-9]` becomes `-`. Longer
/// than 200 characters claude adds a hash Neil does not compute: `None`.
pub(crate) fn project_dir(
    config: &std::path::Path,
    cwd: &std::path::Path,
) -> Option<std::path::PathBuf> {
    let enc: String = cwd
        .to_str()?
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    (enc.len() <= 200).then(|| config.join("projects").join(enc))
}

/// The one transcript `<uuid>.jsonl` in `t.project` written since the teleport started.
/// None when there is none yet or more than one (another claude in the same folder).
pub(crate) fn find_teleported(t: &Teleport) -> Option<String> {
    let mut found = vec![];
    for e in std::fs::read_dir(&t.project).ok()?.flatten() {
        let p = e.path();
        let stem = p.file_stem()?.to_str()?.to_string();
        let fresh = e
            .metadata()
            .and_then(|m| m.modified())
            // file times come from a coarse clock: allow a little slack
            .is_ok_and(|m| m + MTIME_SLACK >= t.since);
        if p.extension().is_some_and(|x| x == "jsonl") && fresh && is_uuid(&stem) {
            found.push(stem);
        }
    }
    (found.len() == 1).then(|| found.remove(0))
}

fn is_uuid(s: &str) -> bool {
    s.len() == 36
        && s.chars().enumerate().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == '-',
            _ => c.is_ascii_hexdigit(),
        })
}

impl Orchestrator {
    /// Store the local claude id of teleported sessions once their transcript appears, so a
    /// restart can offer `claude --resume <it>` (from `tick`).
    pub(crate) async fn note_teleports(&self) {
        self.note_teleports_with(find_teleported).await;
    }

    /// [`Self::note_teleports`] with the directory read given: it runs on the blocking
    /// pool (a slow or remote home directory must not hold up the tick), and only while a
    /// teleport is pending.
    pub(crate) async fn note_teleports_with(
        &self,
        find: impl Fn(&Teleport) -> Option<String> + Send + 'static,
    ) {
        let waiting: Vec<(SessionId, Teleport)> = lock(&self.teleports)
            .iter()
            .map(|(id, t)| (id.clone(), t.clone()))
            .collect();
        if waiting.is_empty() {
            return;
        }
        let look = move || -> Vec<(SessionId, Option<String>, bool)> {
            waiting
                .into_iter()
                .map(|(id, t)| {
                    let old = t.since.elapsed().is_ok_and(|e| e > TELEPORT_LOOKUP);
                    let found = find(&t);
                    (id, found, old)
                })
                .collect()
        };
        // A lookup that could not run (runtime shutting down) is tried on the next tick.
        let Ok(pending) = tokio::task::spawn_blocking(look).await else {
            return;
        };
        for (id, found, old) in pending {
            if let Some(c) = &found {
                self.dbw(&id, self.d.db.set_resume_claude_id(&id, c));
            }
            if found.is_some() || old {
                lock(&self.teleports).remove(&id);
            }
        }
    }
}

#[cfg(test)]
impl Teleport {
    pub(crate) fn at(project: std::path::PathBuf) -> Self {
        Self {
            project,
            since: std::time::SystemTime::now(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worktree_is_under_the_data_dir_and_git_never_stashes() {
        let p = worktree_path(
            std::path::Path::new("/d"),
            Some("acme/api"),
            "session_01AbC",
        );
        assert_eq!(p, std::path::Path::new("/d/worktrees/api/session_01AbC"));
        let p = worktree_path(std::path::Path::new("/d"), Some("../.."), "a/../b");
        assert!(p.starts_with("/d/worktrees/") && !p.to_str().unwrap().contains(".."));
        for a in GIT_STATUS.iter().chain(GIT_WORKTREE_ADD.iter()) {
            assert!(!["stash", "reset", "checkout", "clean", "push"].contains(a));
        }
    }

    #[tokio::test]
    async fn a_dirty_checkout_gets_a_worktree_and_stays_dirty() {
        let t = tempfile::tempdir().unwrap();
        let repo = t.path().join("r");
        std::fs::create_dir(&repo).unwrap();
        let g = |a: &[&str]| {
            std::process::Command::new("git")
                .arg("-C")
                .arg(&repo)
                .args(a)
                .output()
                .unwrap()
        };
        if !g(&["init", "-q"]).status.success() {
            return; // no git here
        }
        std::fs::write(repo.join("f"), "1").unwrap();
        g(&["add", "f"]);
        g(&[
            "-c",
            "user.name=n",
            "-c",
            "user.email=e@x",
            "commit",
            "-qm",
            "m",
        ]);
        let wt = t.path().join("data/worktrees/r/s");
        assert_eq!(work_here(repo.clone(), wt.clone()).await.unwrap(), repo);
        std::fs::write(repo.join("f"), "2").unwrap();
        assert_eq!(work_here(repo.clone(), wt.clone()).await.unwrap(), wt);
        assert!(wt.join("f").is_file());
        assert_eq!(
            std::fs::read_to_string(repo.join("f")).unwrap(),
            "2",
            "never reset"
        );
        // reused, not made again
        assert_eq!(work_here(repo.clone(), wt.clone()).await.unwrap(), wt);
    }

    #[test]
    fn alongside_names_number_up_and_stay_in_the_data_dir() {
        let d = std::path::Path::new("/d");
        assert_eq!(short_id("session_01AbCdEfGhJkMnPq"), "GhJkMnPq");
        let (b1, p1) = alongside_names(d, Some("acme/api"), "GhJkMnPq", 1);
        let (b2, p2) = alongside_names(d, Some("acme/api"), "GhJkMnPq", 2);
        assert_eq!(b1, "neil/GhJkMnPq-1");
        assert_eq!(b2, "neil/GhJkMnPq-2");
        assert_eq!(p1, std::path::Path::new("/d/worktrees/api/GhJkMnPq-1"));
        assert_eq!(p2, std::path::Path::new("/d/worktrees/api/GhJkMnPq-2"));
        for bad in ["", "-x", "a..b", "a b", "/x", "x.lock", "a;b", "x/"] {
            assert!(!branch_ok(bad), "{bad:?}");
        }
        assert!(branch_ok("claude/fix-login_2"));
    }

    #[test]
    fn two_local_sessions_get_two_worktrees_and_nothing_else_moves() {
        let t = tempfile::tempdir().unwrap();
        let (origin, repo, data) = (
            t.path().join("origin"),
            t.path().join("repo"),
            t.path().join("data"),
        );
        let g = |d: &std::path::Path, a: &[&str]| {
            std::process::Command::new("git")
                .arg("-C")
                .arg(d)
                .args(["-c", "user.name=n", "-c", "user.email=e@x"])
                .args(a)
                .output()
                .unwrap()
        };
        std::fs::create_dir(&origin).unwrap();
        if !g(&origin, &["init", "-q", "-b", "main"]).status.success() {
            return; // no git here
        }
        std::fs::write(origin.join("f"), "1").unwrap();
        g(&origin, &["add", "f"]);
        g(&origin, &["commit", "-qm", "m"]);
        g(&origin, &["branch", "claude/x"]);
        assert!(
            std::process::Command::new("git")
                .arg("clone")
                .arg("-q")
                .arg(&origin)
                .arg(&repo)
                .status()
                .unwrap()
                .success()
        );
        std::fs::write(repo.join("f"), "dirty").unwrap();
        let (w1, b1) = make_alongside(&repo, &data, Some("a/api"), "ab12", "claude/x").unwrap();
        let (w2, b2) = make_alongside(&repo, &data, Some("a/api"), "ab12", "claude/x").unwrap();
        assert_eq!((b1.as_str(), b2.as_str()), ("neil/ab12-1", "neil/ab12-2"));
        assert!(w1.join("f").is_file() && w2.join("f").is_file());
        assert_ne!(w1, w2);
        assert_eq!(std::fs::read_to_string(repo.join("f")).unwrap(), "dirty");
        // the cloud branch is untouched, nothing was pushed
        assert!(
            g(&origin, &["branch", "--list", "neil/*"])
                .stdout
                .is_empty()
        );
        remove_alongside(&repo, &w2, &b2);
        assert!(!w2.exists());
        assert!(
            g(&repo, &["branch", "--list", "neil/ab12-2"])
                .stdout
                .is_empty()
        );
        // a branch that is not there: the reason, nothing made
        let e = make_alongside(&repo, &data, Some("a/api"), "ab12", "nope").unwrap_err();
        assert!(e.contains("fetch"), "{e}");
    }

    /// The git calls of an alongside session: never a stash, reset, checkout, clean or push.
    #[test]
    fn alongside_git_calls_never_stash_reset_or_push() {
        let src = include_str!("cloud_follow.rs");
        let body = src.split("fn make_alongside").nth(1).unwrap();
        let body = body.split("#[cfg(test)]").next().unwrap();
        for bad in [
            "\"stash\"",
            "\"reset\"",
            "\"checkout\"",
            "\"clean\"",
            "\"push\"",
        ] {
            assert!(!body.contains(bad), "{bad}");
        }
    }

    #[test]
    fn project_dir_encodes_like_claude() {
        let p = project_dir(
            std::path::Path::new("/c"),
            std::path::Path::new("/home/user/my.repo_x"),
        )
        .unwrap();
        assert_eq!(p, std::path::Path::new("/c/projects/-home-user-my-repo-x"));
        let long = format!("/{}", "a".repeat(250));
        assert!(project_dir(std::path::Path::new("/c"), std::path::Path::new(&long)).is_none());
    }

    #[test]
    fn finds_the_one_new_transcript_only() {
        let t = tempfile::tempdir().unwrap();
        let old = t.path().join("11111111-1111-4111-8111-111111111111.jsonl");
        std::fs::write(&old, "{}").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(700));
        let tp = Teleport {
            project: t.path().into(),
            since: std::time::SystemTime::now(),
        };
        assert_eq!(find_teleported(&tp), None);
        std::fs::write(
            t.path().join("22222222-2222-4222-8222-222222222222.jsonl"),
            "{}",
        )
        .unwrap();
        std::fs::write(t.path().join("notes.jsonl"), "{}").unwrap();
        assert_eq!(
            find_teleported(&tp).as_deref(),
            Some("22222222-2222-4222-8222-222222222222")
        );
        // a second new one (another claude here): ambiguous, nothing is taken
        std::fs::write(
            t.path().join("33333333-3333-4333-8333-333333333333.jsonl"),
            "{}",
        )
        .unwrap();
        assert_eq!(find_teleported(&tp), None);
    }
}
