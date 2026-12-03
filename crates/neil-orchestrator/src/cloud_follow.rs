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
}

impl CloudFollow {
    fn event(self) -> &'static str {
        match self {
            Self::Attach => "session.cloud_attached",
            Self::Teleport => "session.teleported",
        }
    }
}

/// What claude prints when attaching is not enabled for the account (real capture).
pub const ATTACH_UNAVAILABLE: &str = "not enabled for your account";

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
    /// Start a local claude that follows cloud session `id` (see [`CloudFollow`]) in the same
    /// session view. Refused while the session is queued or running, for local sessions, and
    /// when no valid claude.ai id was seen.
    pub async fn follow_cloud(&self, id: &SessionId, how: CloudFollow) -> Result<(), OrchError> {
        if let Some(reason) = self.safe_mode() {
            return Err(OrchError::SafeMode(reason));
        }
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
        let checkout = row.work_dir.as_deref().and_then(|d| {
            let roots = neil_core::local::local_roots(&profile.work_dirs, home.as_deref());
            neil_core::local::resolve_local_dir(std::path::Path::new(d), &roots, home.as_deref())
                .ok()
        });
        let env: EnvId = row.env_id.parse()?;
        let cloud_env_id = neil_core::config::environment(cfg, env.as_str())
            .map(|e| e.cloud_env_id.clone())
            .ok_or_else(|| ConfigError::invalid("environment", format!("unknown {env}")))?;
        let (location, prompt, args) = match how {
            // CloudCliBackend passes the prompt right after `--cloud`: here the id.
            CloudFollow::Attach => (Location::Cloud, csid, vec![]),
            CloudFollow::Teleport => {
                if checkout.is_none() {
                    return Err(OrchError::NotResumable(
                        "teleport needs the session's checkout, and it is gone".into(),
                    ));
                }
                // `--session-id` so `claude --resume` finds the local copy after a restart.
                (
                    Location::Local,
                    String::new(),
                    vec![
                        "--teleport".to_string(),
                        csid,
                        "--session-id".to_string(),
                        id.to_string(),
                    ],
                )
            }
        };
        // Never Neil's own cwd: attach falls back to the profile's folder, as at create.
        let dir = match how {
            CloudFollow::Attach => checkout.or_else(|| profile.work_dir(home.as_deref())),
            CloudFollow::Teleport => checkout,
        };
        let agent = neil_core::Agent::Claude;
        self.d.db.update_status(id, from, SessionStatus::Queued)?;
        if how == CloudFollow::Teleport {
            // From here the work is local: a restart must not re-attach to the cloud copy.
            self.d.db.set_location(id, Location::Local.as_str())?;
            self.d.db.set_resume_claude_id(id, id.as_str())?;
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
                extra: LaunchExtras { args, env: vec![] },
                location,
                permission_mode: profile.permission_mode(),
                granted_env: profile.local_env.clone(),
            },
        );
        self.emit(id, how.event(), json!({})).await;
        self.start_ready_now().await;
        Ok(())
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

fn attach_unavailable_msg() -> String {
    "attaching to an existing cloud session is not enabled for this account; open it on \
     claude.ai or teleport it"
        .into()
}
